// SPDX-License-Identifier: GPL-3.0-only
use anyhow::{Context, Result, bail};
use grammers_client::{Client, tl};
use grammers_session::types::PeerRef;

use super::request;
use crate::model::{
    ChatFolder, Dialog, DialogAction, DialogCategory, FolderEdit, FolderRules,
    validate_folder_title,
};

pub(super) fn affects_dialogs(update: &tl::enums::Update) -> bool {
    use tl::enums::Update::*;
    matches!(
        update,
        ReadHistoryInbox(_)
            | ReadHistoryOutbox(_)
            | ReadChannelInbox(_)
            | ReadChannelOutbox(_)
            | DialogUnreadMark(_)
            | DialogPinned(_)
            | PinnedDialogs(_)
            | FolderPeers(_)
            | NotifySettings(_)
            | DialogFilter(_)
            | DialogFilterOrder(_)
            | DialogFilters
    )
}

pub(super) async fn manage(client: &Client, peer: PeerRef, action: DialogAction) -> Result<()> {
    match action {
        DialogAction::Archive(archive) => {
            request(client.invoke(&tl::functions::folders::EditPeerFolders {
                folder_peers: vec![tl::types::InputFolderPeer {
                    peer: peer.into(),
                    folder_id: i32::from(archive),
                }
                .into()],
            }))
            .await?;
        }
        DialogAction::Pin(pinned) => {
            let accepted = request(client.invoke(&tl::functions::messages::ToggleDialogPin {
                pinned,
                peer: tl::types::InputDialogPeer { peer: peer.into() }.into(),
            }))
            .await?;
            if !accepted {
                bail!("Telegram не подтвердил закрепление.");
            }
        }
        DialogAction::Mute(mute) => {
            let accepted = request(
                client.invoke(&tl::functions::account::UpdateNotifySettings {
                    peer: tl::types::InputNotifyPeer { peer: peer.into() }.into(),
                    settings: tl::types::InputPeerNotifySettings {
                        show_previews: None,
                        silent: None,
                        mute_until: Some(if mute { i32::MAX } else { 0 }),
                        sound: None,
                        stories_muted: None,
                        stories_hide_sender: None,
                        stories_sound: None,
                    }
                    .into(),
                }),
            )
            .await?;
            if !accepted {
                bail!("Telegram не подтвердил изменение уведомлений.");
            }
        }
        DialogAction::Read | DialogAction::Unread => {
            let unread = matches!(action, DialogAction::Unread);
            if !unread {
                request(client.mark_as_read(peer)).await?;
            }
            let accepted = request(client.invoke(&tl::functions::messages::MarkDialogUnread {
                unread,
                parent_peer: None,
                peer: tl::types::InputDialogPeer { peer: peer.into() }.into(),
            }))
            .await?;
            if !accepted {
                bail!("Telegram не подтвердил изменение статуса прочтения.");
            }
        }
    }
    Ok(())
}

fn includes(peers: &[tl::enums::InputPeer], dialog: &Dialog) -> bool {
    use tl::enums::InputPeer::*;
    let input: tl::enums::InputPeer = dialog.peer.into();
    peers.iter().any(|peer| match (peer, &input) {
        (PeerSelf, _) => dialog.self_chat,
        (User(a), User(b)) => a.user_id == b.user_id,
        (Chat(a), Chat(b)) => a.chat_id == b.chat_id,
        (Channel(a), Channel(b)) => a.channel_id == b.channel_id,
        _ => false,
    })
}

fn matches_filter(filter: &tl::types::DialogFilter, dialog: &Dialog) -> bool {
    if includes(&filter.exclude_peers, dialog) {
        return false;
    }
    if includes(&filter.pinned_peers, dialog) || includes(&filter.include_peers, dialog) {
        return true;
    }
    if filter.exclude_archived && dialog.archived
        || filter.exclude_muted && dialog.muted && dialog.mentions == 0
        || filter.exclude_read && dialog.unread == 0 && !dialog.unread_mark
    {
        return false;
    }
    match dialog.category {
        DialogCategory::Contact => filter.contacts,
        DialogCategory::User => filter.non_contacts,
        DialogCategory::Bot => filter.bots,
        DialogCategory::Group => filter.groups,
        DialogCategory::Channel => filter.broadcasts,
    }
}

pub(super) async fn folders(client: &Client, dialogs: &[Dialog]) -> Result<Vec<ChatFolder>> {
    let tl::enums::messages::DialogFilters::Filters(response) =
        request(client.invoke(&tl::functions::messages::GetDialogFilters {})).await?;
    let mut folders = Vec::new();
    for filter in response.filters {
        let (id, title, mut members, pinned, rules) = match filter {
            tl::enums::DialogFilter::Filter(filter) => {
                let members: Vec<_> = dialogs
                    .iter()
                    .filter(|dialog| matches_filter(&filter, dialog))
                    .collect();
                let rules = FolderRules::from_filter(&filter);
                (
                    filter.id,
                    filter.title,
                    members,
                    filter.pinned_peers,
                    Some(rules),
                )
            }
            tl::enums::DialogFilter::Chatlist(filter) => {
                let members: Vec<_> = dialogs
                    .iter()
                    .filter(|dialog| {
                        includes(&filter.include_peers, dialog)
                            || includes(&filter.pinned_peers, dialog)
                    })
                    .collect();
                (filter.id, filter.title, members, filter.pinned_peers, None)
            }
            _ => continue,
        };
        members.sort_by_key(|dialog| {
            pinned
                .iter()
                .position(|peer| includes(std::slice::from_ref(peer), dialog))
                .unwrap_or(usize::MAX)
        });
        let tl::enums::TextWithEntities::Entities(title) = title;
        folders.push(ChatFolder {
            id,
            title: title.text,
            members: members.into_iter().map(|dialog| dialog.peer.id).collect(),
            rules,
        });
    }
    Ok(folders)
}

fn plain_title(title: &str) -> tl::enums::TextWithEntities {
    tl::types::TextWithEntities {
        text: title.to_owned(),
        entities: Vec::new(),
    }
    .into()
}

fn prepare_filter(
    filters: Vec<tl::enums::DialogFilter>,
    edit: &FolderEdit,
) -> Result<tl::types::DialogFilter> {
    validate_folder_title(&edit.title).map_err(anyhow::Error::msg)?;
    if !(2..=1000).contains(&edit.id) || edit.included.len() > 100 {
        bail!("Неверные параметры папки.");
    }
    let existing = filters.into_iter().find(|filter| match filter {
        tl::enums::DialogFilter::Filter(filter) => filter.id == edit.id,
        tl::enums::DialogFilter::Chatlist(filter) => filter.id == edit.id,
        _ => false,
    });
    let mut filter = match (&edit.expected, existing) {
        (None, None) => tl::types::DialogFilter {
            contacts: false,
            non_contacts: false,
            groups: false,
            broadcasts: false,
            bots: false,
            exclude_muted: false,
            exclude_read: false,
            exclude_archived: false,
            title_noanimate: false,
            id: edit.id,
            title: plain_title(&edit.title),
            emoticon: None,
            color: None,
            pinned_peers: Vec::new(),
            include_peers: edit.included.iter().copied().map(Into::into).collect(),
            exclude_peers: Vec::new(),
        },
        (Some((expected_title, expected_rules)), Some(tl::enums::DialogFilter::Filter(filter))) => {
            let tl::enums::TextWithEntities::Entities(title) = &filter.title;
            if title.text != *expected_title || FolderRules::from_filter(&filter) != *expected_rules
            {
                bail!(
                    "Папка изменилась на другом устройстве. Обновите список и откройте редактор снова."
                );
            }
            filter
        }
        _ => bail!("Папка изменилась или выбранный ID уже занят. Обновите список."),
    };
    let tl::enums::TextWithEntities::Entities(title) = &filter.title;
    if title.text != edit.title {
        filter.title = plain_title(&edit.title);
    }
    edit.rules.apply(&mut filter);
    if !edit.rules.has_categories()
        && filter.include_peers.is_empty()
        && filter.pinned_peers.is_empty()
    {
        bail!("Выберите хотя бы одну категорию или чат.");
    }
    Ok(filter)
}

pub(super) async fn save_folder(client: &Client, edit: &FolderEdit) -> Result<()> {
    let tl::enums::messages::DialogFilters::Filters(response) =
        request(client.invoke(&tl::functions::messages::GetDialogFilters {})).await?;
    let filter = prepare_filter(response.filters, edit)?;
    let accepted = request(client.invoke(&tl::functions::messages::UpdateDialogFilter {
        id: edit.id,
        filter: Some(filter.into()),
    }))
    .await
    .context("Не удалось подтвердить сохранение папки. Обновите список перед повтором.")?;
    if !accepted {
        bail!("Telegram не подтвердил сохранение папки.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use grammers_session::types::PeerId;

    #[test]
    fn editing_preserves_explicit_peers_and_detects_conflicts() {
        let peer = PeerRef {
            id: PeerId::user(5).unwrap(),
            auth: Default::default(),
        };
        let mut edit = FolderEdit {
            id: 2,
            expected: None,
            title: "Работа".into(),
            rules: FolderRules::default(),
            included: vec![peer],
        };
        let mut existing = prepare_filter(Vec::new(), &edit).unwrap();
        existing.color = Some(2);
        existing.pinned_peers = vec![peer.into()];
        edit.expected = Some((edit.title.clone(), edit.rules));
        edit.title = "Проект".into();
        edit.rules.groups = true;
        edit.included.clear();
        let changed = prepare_filter(vec![existing.clone().into()], &edit).unwrap();
        assert_eq!(changed.include_peers, existing.include_peers);
        assert_eq!(changed.pinned_peers, existing.pinned_peers);
        assert_eq!(changed.color, Some(2));
        assert!(changed.groups);
        assert!(prepare_filter(vec![changed.into()], &edit).is_err());
    }
}

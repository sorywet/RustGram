// SPDX-License-Identifier: GPL-3.0-only
use anyhow::{Result, bail};
use grammers_client::{Client, tl};
use grammers_session::types::PeerRef;

use super::request;
use crate::model::{ChatFolder, Dialog, DialogAction, DialogCategory};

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
        let (id, title, mut members, pinned) = match filter {
            tl::enums::DialogFilter::Filter(filter) => {
                let members: Vec<_> = dialogs
                    .iter()
                    .filter(|dialog| matches_filter(&filter, dialog))
                    .collect();
                (filter.id, filter.title, members, filter.pinned_peers)
            }
            tl::enums::DialogFilter::Chatlist(filter) => {
                let members: Vec<_> = dialogs
                    .iter()
                    .filter(|dialog| {
                        includes(&filter.include_peers, dialog)
                            || includes(&filter.pinned_peers, dialog)
                    })
                    .collect();
                (filter.id, filter.title, members, filter.pinned_peers)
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
        });
    }
    Ok(folders)
}

//! Deleting conversations from the session list. agy does it, for good and without a check whether
//! a conversation is still open, so xagy asks first.

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};

use crate::acp::AcpBackend;
use crate::app::agy_data::{delete_conversations, deletion_size};
use crate::app::run_command::report_error;
use crate::app::send::{Open, open_now};
use crate::app::session_list::{time_ago, unix_now, unix_seconds};
use crate::app::state::{ActiveModal, AppState, UiAsyncEvent};

#[derive(Debug, Clone)]
pub struct DeleteRequest {
    pub ids: Vec<String>,
    /// Title and time of each.
    pub rows: Vec<(String, String)>,
    /// What agy says it will free. None until it has answered.
    pub size: Option<String>,
    pub has_current: bool,
    /// One of them may be open in another window.
    pub used_recently: bool,
    /// The cursor is on Delete, not on Cancel.
    pub on_delete: bool,
}

impl AppState {
    /// Mark the selected conversation for deleting several at once, and move on.
    pub fn toggle_selected_mark(&mut self) {
        let Some(id) = self.selected_session_id() else {
            return;
        };
        if self.favorites.contains(&id) {
            self.set_toast("Favorites are protected · remove the star first");
            return;
        }
        if self.session_marks.contains(&id) {
            self.session_marks.retain(|m| *m != id);
        } else {
            self.session_marks.push(id);
        }
    }

    /// Mark everything in the filtered list except favorites, or unmark it again.
    pub fn toggle_all_marks(&mut self) {
        let ids: Vec<String> = self
            .filtered_sessions()
            .into_iter()
            .map(|s| s.session_id.clone())
            .filter(|id| !self.favorites.contains(id))
            .collect();
        if ids.iter().all(|id| self.session_marks.contains(id)) {
            self.session_marks.retain(|m| !ids.contains(m));
        } else {
            for id in ids {
                if !self.session_marks.contains(&id) {
                    self.session_marks.push(id);
                }
            }
        }
    }

    pub fn selected_session_id(&self) -> Option<String> {
        self.filtered_sessions()
            .get(self.session_selected)
            .map(|s| s.session_id.clone())
    }

    /// Ask before deleting the marked conversations, or the selected one if none is marked.
    pub fn ask_to_delete(&mut self) {
        let ids = if self.session_marks.is_empty() {
            self.selected_session_id().into_iter().collect()
        } else {
            self.session_marks.clone()
        };
        if ids.is_empty() {
            return;
        }
        if let Some(e) = &self.favorites_error {
            let text = format!("Nothing deleted: the favorites cannot be read · {e}");
            self.set_toast(text);
            return;
        }
        if ids.iter().any(|id| self.favorites.contains(id)) {
            self.set_toast("Favorites are protected · remove the star first");
            return;
        }
        let has_current = self.session_id.as_ref().is_some_and(|c| ids.contains(c));
        if has_current && self.streaming {
            self.set_toast("agy is working in this conversation · interrupt it first");
            return;
        }
        let chosen: Vec<_> = self
            .session_list
            .iter()
            .filter(|s| ids.contains(&s.session_id))
            .collect();
        let rows = chosen
            .iter()
            .map(|s| {
                let time = s.updated_at.as_deref().map(time_ago).unwrap_or_default();
                (s.display_title().to_string(), time)
            })
            .collect();
        let used_recently = chosen.iter().any(|s| {
            self.session_id.as_ref() != Some(&s.session_id)
                && s.updated_at
                    .as_deref()
                    .and_then(unix_seconds)
                    .is_some_and(|t| unix_now() - t < 600)
        });
        if let Some(tx) = self.ui_tx.clone() {
            let (ids, is_demo) = (ids.clone(), self.is_demo);
            tokio::spawn(async move {
                if let Some(size) = deletion_size(&ids, is_demo).await {
                    let _ = tx.send(UiAsyncEvent::DeletionSize { ids, size });
                }
            });
        }
        self.delete_request = Some(DeleteRequest {
            ids,
            rows,
            size: None,
            has_current,
            used_recently,
            on_delete: false,
        });
        self.modal = ActiveModal::DeleteSessions;
    }

    pub fn sessions_deleted(&mut self, ids: &[String], result: Result<(), String>) {
        match result {
            Ok(()) => {
                crate::app::image_store::delete_session_images(
                    self.session_images_dir.as_deref(),
                    ids,
                );
                self.set_toast(match ids.len() {
                    1 => "Deleted 1 conversation".to_string(),
                    n => format!("Deleted {n} conversations"),
                });
            }
            Err(e) => {
                // Show them again
                self.deleted_sessions.retain(|d| !ids.contains(d));
                self.set_toast(format!("Not deleted: {e}"));
            }
        }
    }
}

pub async fn handle_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let Some(request) = app.delete_request.as_mut() else {
        app.modal = ActiveModal::SessionSwitcher;
        return;
    };
    match key.code {
        KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
            request.on_delete = !request.on_delete;
        }
        KeyCode::Char('h' | 'l') => request.on_delete = !request.on_delete,
        KeyCode::Char('y' | 'Y') => delete(app, backend).await,
        KeyCode::Enter if request.on_delete => delete(app, backend).await,
        KeyCode::Enter | KeyCode::Esc | KeyCode::Char('n' | 'N' | 'q') => {
            app.delete_request = None;
            app.modal = ActiveModal::SessionSwitcher;
        }
        _ => {}
    }
}

async fn delete(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(request) = app.delete_request.take() else {
        return;
    };
    app.modal = ActiveModal::SessionSwitcher;
    let Some(tx) = app.ui_tx.clone() else {
        return;
    };
    let ids = request.ids;
    if request.has_current {
        // agy must not write to a conversation that is being deleted
        let old = app.session_id.clone();
        open_now(app, backend, Open::New).await;
        app.modal = ActiveModal::SessionSwitcher;
        if app.session_id == old && !app.is_demo {
            return; // the reason is on screen
        }
        if let Some(old) = old
            && let Err(e) = backend.close_session(&old).await
        {
            report_error(app, "Not deleted", &e);
            return;
        }
    }
    // Others may still be open from before. agy says no if they are not.
    for id in ids.iter().filter(|id| app.opened_sessions.remove(*id)) {
        let _ = backend.close_session(id).await;
    }
    // Hidden from now on: agy keeps listing conversations it had open after they are deleted
    app.deleted_sessions.extend(ids.iter().cloned());
    app.session_marks.retain(|m| !ids.contains(m));
    app.set_toast("Deleting…");
    let is_demo = app.is_demo;
    tokio::spawn(async move {
        let result = delete_conversations(&ids, is_demo).await;
        let _ = tx.send(UiAsyncEvent::SessionsDeleted { ids, result });
    });
}

use crate::App;
use serde_json::{json, Value};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use tokio::sync::mpsc;

fn matches(label: &str, query: &str) -> bool {
    label.to_lowercase().contains(&query.trim().to_lowercase())
}

fn send(tx: &mpsc::UnboundedSender<(String, Value)>, method: &str, params: Value) {
    let _ = tx.send((method.into(), params));
}

pub(crate) fn install(ui: &App, command_tx: mpsc::UnboundedSender<(String, Value)>) {
    ui.on_dashboard_macro_limit(|stacked| crate::config::dashboard::macro_limit(stacked) as i32);
    ui.on_dashboard_manual_rows(|source, selection, limit| {
        crate::state::models::selected_macro_rows(source, selection, limit, |row| &row.name, false)
    });
    ui.on_dashboard_automatic_rows(|source, selection, limit| {
        crate::state::models::selected_macro_rows(source, selection, limit, |row| &row.name, true)
    });
    ui.on_locale_text(|language, key| crate::i18n::text(&language, &key).into());
    ui.on_fill_text(|text, token, value| text.replace(token.as_str(), value.as_str()).into());
    ui.on_startup_component_name(|language, id| crate::i18n::component(&language, &id).into());
    ui.on_startup_component_state(|components, id| {
        components
            .iter()
            .find(|component| component.id == id)
            .map(|component| component.state)
            .unwrap_or_default()
    });
    ui.set_language(crate::config::dashboard::language().into());
    let weak = ui.as_weak();
    ui.on_keyboard_input(move |key| {
        let weak = weak.clone();
        let text = if key == "backspace" {
            Key::Backspace.into()
        } else {
            key
        };
        // Deliver the key after the touch handler returns, to whichever input holds focus.
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(app) = weak.upgrade().filter(|app| app.get_touch_keyboard_open()) {
                app.window()
                    .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                app.window()
                    .dispatch_event(WindowEvent::KeyReleased { text });
            }
        });
    });
    let weak = ui.as_weak();
    ui.on_choose_language(move |lang| {
        if let Some(app) = weak.upgrade() {
            match crate::config::dashboard::save_language(&lang) {
                Ok(()) => app.set_language(lang),
                Err(e) => app.set_feedback(e.to_string().into()),
            }
        }
    });
    install_update_queue(ui, command_tx.clone());
    ui.on_matches(|label, query| matches(&label, &query));
    // Virtual devices come first in the audio list; the audio page splits it at this count.
    ui.on_audio_virtual_count(|rows| rows.iter().filter(|row| !row.physical).count() as i32);
    // Search filtering happens here so hidden rows leave no gaps in the grid.
    ui.on_filter_names(|names, query| {
        let shown: Vec<_> = names.iter().filter(|name| matches(name, &query)).collect();
        slint::ModelRc::new(slint::VecModel::from(shown))
    });
    ui.on_filter_rows(|rows, query| {
        let shown: Vec<_> = rows
            .iter()
            .filter(|row| matches(&row.label, &query))
            .collect();
        slint::ModelRc::new(slint::VecModel::from(shown))
    });
    ui.on_filter_points(|rows, query| {
        let shown: Vec<_> = rows
            .iter()
            .filter(|row| matches(&row.label, &query) || matches(&row.subtitle, &query))
            .collect();
        slint::ModelRc::new(slint::VecModel::from(shown))
    });
    {
        let tx = command_tx.clone();
        ui.on_remove_interaction(move |uuid| {
            send(&tx, "remove_interaction", json!({"uuid": uuid.as_str()}));
        });
    }
    let tx = command_tx.clone();
    let weak = ui.as_weak();
    let ticket = std::cell::Cell::new(0i32);
    ui.on_trigger_macro(move |name| {
        let Some(app) = weak
            .upgrade()
            .filter(|app| app.get_connection() == "Connected")
        else {
            return;
        };
        if app
            .get_dashboard_macro_list()
            .iter()
            .any(|row| row.name == name && row.state == "loading")
        {
            return;
        }
        let run_ticket = ticket.get().wrapping_add(1);
        ticket.set(run_ticket);
        crate::state::models::macro_run_state(&app, &name, run_ticket, "loading");
        send(
            &tx,
            "trigger_macro",
            json!({"macro":name.as_str(), "_kiosk_ticket":run_ticket}),
        );
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::from_secs(10), move || {
            if let Some(app) = weak.upgrade() {
                if app.get_dashboard_macro_list().iter().any(|row| {
                    row.name == name && row.ticket == run_ticket && row.state == "loading"
                }) {
                    complete_macro(&app, name, run_ticket, false);
                }
            }
        });
    });
    let tx = command_tx.clone();
    ui.on_toggle_auto_macro(move |name, enable| {
        send(
            &tx,
            "toggle_auto_macro",
            json!({"name":name.as_str(),"enable":enable}),
        )
    });
    let tx = command_tx.clone();
    ui.on_toggle_channel_point(move |payload| {
        if let Ok(point) = serde_json::from_str::<Value>(&payload) {
            send(
                &tx,
                "toggle_channel_point",
                json!({"state":"toggle","channel_point":point}),
            );
        }
    });
    {
        let tx = command_tx.clone();
        ui.on_music_action(move |action| {
            send(
                &tx,
                &format!("music_{}", action.replace('-', "_")),
                json!({}),
            );
        });
    }
    {
        let tx = command_tx.clone();
        let weak = ui.as_weak();
        let generation = std::rc::Rc::new(std::cell::Cell::new(0u64));
        ui.on_speedtest_start(move || {
            let Some(app) = weak.upgrade() else { return };
            if app.get_connection() != "Connected"
                || app.get_speedtest_starting()
                || app.get_speedtest_running()
            {
                return;
            }
            send(&tx, "speedtest", json!({"action":"start"}));
            app.set_speedtest_starting(true);
            app.set_speedtest_error("".into());
            let ticket = generation.get().wrapping_add(1);
            generation.set(ticket);
            let current = generation.clone();
            let weak = weak.clone();
            slint::Timer::single_shot(std::time::Duration::from_secs(3), move || {
                if current.get() == ticket {
                    if let Some(app) = weak.upgrade() {
                        app.set_speedtest_starting(false);
                    }
                }
            });
        });
        let tx = command_tx.clone();
        ui.on_speedtest_status(move || send(&tx, "speedtest", json!({"action":"status"})));
    }
    {
        let tx = command_tx.clone();
        ui.on_update_refresh(move || send(&tx, "update_refresh", json!({})));
    }
    let tx = command_tx.clone();
    ui.on_run_update(move |name| send(&tx, "update", json!({"name":name.as_str()})));
    let tx = command_tx.clone();
    let weak = ui.as_weak();
    ui.on_change_volume(move |item, volume, mute| {
        if item.physical {
            crate::audio::physical_volume(
                weak.clone(),
                item.id.to_string(),
                (!mute).then_some(volume),
            );
        } else {
            send(
                &tx,
                "set_volume",
                json!({"interface":item.id.as_str(),"volume":volume}),
            );
        }
    });
    let tx = command_tx.clone();
    ui.on_link_output(move |id, output, linked| {
        send(
            &tx,
            "link_sink",
            json!({"interface":id.as_str(),"output":output.as_str(),"linked":linked}),
        )
    });
    let tx = command_tx.clone();
    ui.on_per_link_control(move |id, enabled| {
        send(
            &tx,
            "set_per_link_control",
            json!({"interface":id.as_str(),"enabled":enabled}),
        )
    });
    ui.on_link_volume(move |id, output, volume| {
        send(
            &command_tx,
            "set_link_volume",
            json!({"interface":id.as_str(),"output":output.as_str(),"volume":volume}),
        )
    });
}

pub(crate) fn complete_macro(app: &App, name: slint::SharedString, ticket: i32, success: bool) {
    crate::state::models::macro_run_state(
        app,
        &name,
        ticket,
        if success { "success" } else { "error" },
    );
    let weak = app.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(2500), move || {
        if let Some(app) = weak.upgrade() {
            crate::state::models::macro_run_state(&app, &name, ticket, "");
        }
    });
}

fn install_update_queue(ui: &App, tx: mpsc::UnboundedSender<(String, Value)>) {
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};
    let queue = Rc::new(RefCell::new(VecDeque::<String>::new()));
    let weak = ui.as_weak();
    let jobs = queue.clone();
    ui.on_update_all(move || {
        let Some(app) = weak.upgrade() else { return };
        if !app.get_updating_manager().is_empty() || app.get_updates().iter().any(|r| r.busy) {
            return;
        }
        let mut names: Vec<_> = app
            .get_updates()
            .iter()
            .filter(|r| r.active)
            .map(|r| r.id.to_string())
            .collect();
        names.sort_by_key(|name| name == "backend");
        if names.is_empty() {
            return;
        }
        *jobs.borrow_mut() = names.into();
        app.invoke_advance_updates();
    });
    let weak = ui.as_weak();
    let jobs = queue.clone();
    ui.on_advance_updates(move || {
        let Some(app) = weak.upgrade() else { return };
        let current = app.get_updating_manager();
        let rows = app.get_updates();
        if rows.iter().any(|r| r.busy || (r.id == current && r.active)) {
            return;
        }
        while let Some(name) = jobs.borrow_mut().pop_front() {
            if rows.iter().any(|r| r.id.as_str() == name && r.active) {
                app.set_updating_manager(name.as_str().into());
                send(&tx, "update", json!({"name":name}));
                return;
            }
        }
        if !current.is_empty() {
            app.set_updating_manager("".into());
            send(&tx, "update_refresh", json!({}));
        }
    });
    let weak = ui.as_weak();
    ui.on_cancel_updates(move || {
        queue.borrow_mut().clear();
        if let Some(app) = weak.upgrade() {
            app.set_updating_manager("".into());
        }
    });
}

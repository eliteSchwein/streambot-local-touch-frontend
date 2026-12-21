use super::*;
use serde_json::json;
use slint::platform::{software_renderer::MinimalSoftwareWindow, Platform, WindowAdapter};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::winit_030::{
    winit::{
        event::ElementState,
        keyboard::{KeyCode, ModifiersState, PhysicalKey},
    },
    EventResult,
};
use slint::{LogicalPosition, Model, ModelRc, PhysicalSize, PlatformError, Rgb8Pixel, VecModel};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

struct TestDisplay {
    window: Rc<MinimalSoftwareWindow>,
    started: Instant,
    elapsed_offset: Rc<Cell<Duration>>,
}

impl Platform for TestDisplay {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.started.elapsed() + self.elapsed_offset.get()
    }
}

#[test]
fn startup_components_track_backend_and_navigation_reveals() {
    let window = MinimalSoftwareWindow::new(Default::default());
    let elapsed_offset = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(TestDisplay {
        window: window.clone(),
        started: Instant::now(),
        elapsed_offset: elapsed_offset.clone(),
    }))
    .unwrap();
    let app = App::new().unwrap();
    app.show().unwrap();
    window.set_size(PhysicalSize::new(800, 480));
    let active_pill = Rgb8Pixel {
        r: 0xa8,
        g: 0xc7,
        b: 0xfa,
    };
    let mut buffer = vec![Rgb8Pixel::default(); 800 * 480];
    let mut render = |advance_ms| {
        elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(advance_ms));
        slint::platform::update_timers_and_animations();
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 800);
        });
        buffer[440 * 800 + 221]
    };

    assert_eq!(render(0), active_pill);
    backend::apply_startup_status(
        &app,
        &json!({
            "ready": false,
            "components": [
                {"id": "variables", "state": "ready", "duration_ms": 8},
                {"id": "audio", "state": "loading"},
                {"id": "obs", "state": "loading"},
                {"id": "tts", "state": "pending"},
            ],
        }),
    );
    let components = app.get_startup_components();
    assert_eq!(components.row_count(), 4);
    assert_eq!(components.row_data(0).unwrap().id, "audio");
    assert_eq!(components.row_data(1).unwrap().state, "loading");
    assert_eq!(render(0), active_pill, "navigation is visible during boot");

    backend::apply_startup_status(
        &app,
        &json!({
            "ready": false,
            "components": [
                {"id": "audio", "state": "ready"},
                {"id": "obs", "state": "failed"},
                {"id": "tts", "state": "loading"},
            ],
        }),
    );
    let components = app.get_startup_components();
    assert_eq!(components.row_data(0).unwrap().id, "tts");
    assert_eq!(components.row_data(1).unwrap().state, "failed");
    assert!(!app.get_backend_ready());

    backend::apply_startup_status(
        &app,
        &json!({
            "ready": false, "dashboard_ready": true,
            "components": [{"id": "music_player", "state": "loading"}],
        }),
    );
    assert!(app.get_backend_ready());
    assert_eq!(
        app.get_startup_components().row_data(0).unwrap().state,
        "loading"
    );
    app.set_connection("Connecting…".into());
    assert_eq!(render(2000), active_pill);

    app.set_connection("Connected".into());
    let first_frame = render(0);
    backend::apply_startup_components(&app, &json!([{"id": "music_player", "state": "ready"}]));
    assert_eq!(
        app.get_startup_components().row_data(0).unwrap().state,
        "ready"
    );
    assert_ne!(first_frame, active_pill, "the reveal starts on connection");
    assert_ne!(render(300), first_frame, "navigation reveals over time");
    assert_eq!(render(900), active_pill);

    app.set_connection("Disconnected — retrying".into());
    assert_eq!(render(0), active_pill, "navigation stays available offline");
    app.set_connection("Connected".into());
    assert_ne!(render(0), active_pill, "the reveal restarts on reconnect");
    assert_eq!(render(1200), active_pill);

    app.set_connection("Backend not ready".into());
    backend::apply_startup_status(
        &app,
        &json!({
            "ready": false, "components": [{"id": "audio", "state": "pending"}],
        }),
    );
    assert!(!app.get_backend_ready());
    assert_eq!(
        app.get_startup_components().row_data(0).unwrap().state,
        "pending"
    );
}

#[test]
fn page_and_dialog_animations_are_timed() {
    let window = MinimalSoftwareWindow::new(Default::default());
    let elapsed_offset = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(TestDisplay {
        window: window.clone(),
        started: Instant::now(),
        elapsed_offset: elapsed_offset.clone(),
    }))
    .unwrap();
    let app = App::new().unwrap();
    app.show().unwrap();
    window.set_size(PhysicalSize::new(800, 480));
    app.set_connection("Connected".into());
    app.set_battery_percent(68);

    let mut buffer = vec![Rgb8Pixel::default(); 800 * 480];
    let mut render = |advance_ms| {
        elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(advance_ms));
        slint::platform::update_timers_and_animations();
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 800);
        });
        buffer.clone()
    };

    let active_pill = Rgb8Pixel {
        r: 0xa8,
        g: 0xc7,
        b: 0xfa,
    };
    let first_connected_frame = render(0);
    assert_ne!(
        first_connected_frame[440 * 800 + 221],
        active_pill,
        "a connection before the first frame still starts the reveal"
    );
    let home = render(1200);
    for event in [
        WindowEvent::PointerPressed {
            position: LogicalPosition::new(318., 454.),
            button: PointerEventButton::Left,
        },
        WindowEvent::PointerReleased {
            position: LogicalPosition::new(318., 454.),
            button: PointerEventButton::Left,
        },
    ] {
        app.window().dispatch_event(event);
    }
    assert_eq!(app.get_page(), 1, "the audio page was selected");
    let slide_start = render(0);
    let slide_middle = render(160);
    let audio = render(400);
    assert_ne!(slide_middle, slide_start, "the page slide advances");
    assert_ne!(
        slide_middle, audio,
        "the page slide reaches its final frame"
    );

    for event in [
        WindowEvent::PointerPressed {
            position: LogicalPosition::new(50., 454.),
            button: PointerEventButton::Left,
        },
        WindowEvent::PointerReleased {
            position: LogicalPosition::new(50., 454.),
            button: PointerEventButton::Left,
        },
    ] {
        app.window().dispatch_event(event);
    }
    assert!(
        app.get_power_details_open(),
        "the battery dialog was opened"
    );
    let dialog_start = render(0);
    let dialog_middle = render(120);
    let dialog = render(200);
    assert_ne!(dialog_middle, dialog_start, "the dialog entrance advances");
    assert_ne!(
        dialog_middle, dialog,
        "the dialog entrance reaches its final frame"
    );
    assert_ne!(dialog, audio, "the dialog scrim is rendered");
    assert_ne!(home, audio, "navigation changed the visible page");
}

#[test]
fn page_buttons_stay_centered_with_battery_and_edit_controls() {
    let window = MinimalSoftwareWindow::new(Default::default());
    let elapsed_offset = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(TestDisplay {
        window: window.clone(),
        started: Instant::now(),
        elapsed_offset: elapsed_offset.clone(),
    }))
    .unwrap();
    let app = App::new().unwrap();
    app.show().unwrap();
    window.set_size(PhysicalSize::new(700, 450));
    let mut buffer = vec![Rgb8Pixel::default(); 700 * 450];
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 700);
    });
    app.set_connection("Connected".into());
    for _ in 0..12 {
        elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(100));
        slint::platform::update_timers_and_animations();
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 700);
        });
    }
    app.set_battery_percent(68);
    app.set_dev_page_enabled(true);

    let primary = Rgb8Pixel {
        r: 0xa8,
        g: 0xc7,
        b: 0xfa,
    };
    let mut pill_bounds = || {
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 700);
        });
        let row = &buffer[410 * 700..411 * 700];
        let left = row.iter().position(|&pixel| pixel == primary).unwrap();
        let right = row.iter().rposition(|&pixel| pixel == primary).unwrap();
        (left, right)
    };
    let (home_left, _) = pill_bounds();
    assert!(home_left >= 134, "Home clears the edit button");
    app.set_page(5);
    let (_, dev_right) = pill_bounds();
    assert!(
        (home_left + dev_right).abs_diff(699) <= 1,
        "the page buttons are centered"
    );
    app.set_page(0);

    for event in [
        WindowEvent::PointerPressed {
            position: LogicalPosition::new(114., 424.),
            button: PointerEventButton::Left,
        },
        WindowEvent::PointerReleased {
            position: LogicalPosition::new(114., 424.),
            button: PointerEventButton::Left,
        },
    ] {
        app.window().dispatch_event(event);
    }
    assert!(
        app.get_dashboard_editing(),
        "the edit button sits beside the battery"
    );
    assert!(!app.get_power_details_open());
}

#[test]
fn dashboard_playback_controls_share_a_center_line() {
    let window = MinimalSoftwareWindow::new(Default::default());
    let elapsed_offset = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(TestDisplay {
        window: window.clone(),
        started: Instant::now(),
        elapsed_offset: elapsed_offset.clone(),
    }))
    .unwrap();
    let app = App::new().unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    ui_handlers::install(&app, tx);
    app.show().unwrap();
    window.set_size(PhysicalSize::new(800, 480));
    let mut buffer = vec![Rgb8Pixel::default(); 800 * 480];
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    app.set_connection("Connected".into());
    for _ in 0..12 {
        elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(100));
        slint::platform::update_timers_and_animations();
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 800);
        });
    }
    let (action_tx, action_rx) = std::sync::mpsc::channel();
    app.on_music_action(move |action| action_tx.send(action).unwrap());

    let primary = Rgb8Pixel {
        r: 0xa8,
        g: 0xc7,
        b: 0xfa,
    };
    let icon_color = Rgb8Pixel {
        r: 0x06,
        g: 0x2e,
        b: 0x6f,
    };
    app.set_right_slot_0("macros".into());
    let mut store = crate::state::store::Store::default();
    crate::notifications::apply(
        &app,
        &mut store,
        "notify_music_update",
        &json!({"title": "Previous session", "status": "playing"}),
    );
    app.set_cava_bars(ModelRc::new(VecModel::from(vec![45.0; 5])));
    backend::clear_dashboard_session(&app, &mut store);
    assert!(app.get_music_title().is_empty());
    assert!(!app.get_music_playing());
    assert!(app.get_cava_bars().iter().all(|level| level == 0.0));
    backend::apply_startup_components(
        &app,
        &json!([{"id": "music_player", "state": "pending"}]),
    );
    assert!(!app.get_music_visible(), "startup keeps the configured macro card");
    assert_eq!(app.get_right_slot_0(), "macros");
    backend::apply_startup_components(
        &app,
        &json!([{"id": "music_player", "state": "ready"}]),
    );
    app.set_right_slot_0("music".into());
    app.set_cava_bars(ModelRc::default());
    app.set_music_shuffle(true);
    app.set_music_loop(true);

    for lower_slot in ["", "interactions"] {
        app.set_right_slot_1(lower_slot.into());
        for (playing, expected_action) in [(false, "play"), (true, "pause")] {
            app.set_music_playing(playing);
            window.draw_if_needed(|r| {
                r.render(&mut buffer, 800);
            });
            let center_y = |columns: std::ops::Range<usize>, color| {
                let mut rows = buffer[..428 * 800]
                    .chunks_exact(800)
                    .enumerate()
                    .filter(|(_, row)| row[columns.clone()].contains(&color))
                    .map(|(y, _)| y);
                let top = rows.next().unwrap();
                let bottom = rows.last().unwrap_or(top);
                (top + bottom) / 2
            };
            let center = center_y(549..646, primary);
            assert!(center.abs_diff(center_y(423..499, primary)) <= 1);
            assert!(center.abs_diff(center_y(696..775, primary)) <= 1);
            assert!(center.abs_diff(center_y(549..646, icon_color)) <= 1);

            let position = LogicalPosition::new(597., center as f32);
            let tap_playback = || {
                app.window().dispatch_event(WindowEvent::PointerPressed {
                    position,
                    button: PointerEventButton::Left,
                });
                app.window().dispatch_event(WindowEvent::PointerReleased {
                    position,
                    button: PointerEventButton::Left,
                });
            };

            for state in ["pending", "loading"] {
                backend::apply_startup_components(
                    &app,
                    &json!([{"id": "music_player", "state": state}]),
                );
                window.draw_if_needed(|r| {
                    r.render(&mut buffer, 800);
                });

                let inset = if lower_slot.is_empty() { 20 } else { 14 };
                let spinner_x = 404 + inset;
                let spinner_y = 10 + inset;
                let spinner_pixels = |pixels: &[Rgb8Pixel]| -> Vec<Rgb8Pixel> {
                    pixels
                        .chunks_exact(800)
                        .skip(spinner_y)
                        .take(16)
                        .flat_map(|row| row[spinner_x..spinner_x + 16].iter().copied())
                        .collect()
                };
                let first_frame = spinner_pixels(&buffer);
                assert!(
                    first_frame.contains(&primary),
                    "{state} shows the loading circle"
                );

                elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(150));
                slint::platform::update_timers_and_animations();
                window.draw_if_needed(|r| {
                    r.render(&mut buffer, 800);
                });
                assert!(
                    spinner_pixels(&buffer) != first_frame,
                    "{state} animates the loading circle"
                );
                tap_playback();
                assert!(action_rx.try_recv().is_err(), "{state} disables playback");
            }

            backend::apply_startup_components(
                &app,
                &json!([{"id": "music_player", "state": "ready"}]),
            );
            window.draw_if_needed(|r| {
                r.render(&mut buffer, 800);
            });
            tap_playback();
            assert_eq!(action_rx.try_recv().unwrap(), expected_action);
        }
    }
}

#[test]
fn dashboard_macro_cards_keep_separate_selections_and_use_the_available_height() {
    let window = MinimalSoftwareWindow::new(Default::default());
    slint::platform::set_platform(Box::new(TestDisplay {
        window: window.clone(),
        started: Instant::now(),
        elapsed_offset: Rc::new(Cell::new(Duration::ZERO)),
    }))
    .unwrap();
    let app = App::new().unwrap();
    app.show().unwrap();
    window.set_size(PhysicalSize::new(800, 480));
    let (tx, _rx) = mpsc::unbounded_channel();
    ui_handlers::install(&app, tx);
    let store = Arc::new(Mutex::new(Store::default()));
    dashboard_editor::install(&app, store.clone());
    app.set_connection("Connected".into());

    let names: Vec<_> = (1..=10).map(|index| format!("Macro {index}")).collect();
    {
        let mut store = store.lock().unwrap();
        let manual = names
            .iter()
            .map(|name| (name.clone(), json!({})))
            .collect::<serde_json::Map<_, _>>();
        notifications::apply(
            &app,
            &mut store,
            "notify_macro_update",
            &json!({"macros": manual}),
        );
        let automatic = names
            .iter()
            .map(|name| json!({"name": name, "enabled": true}))
            .collect::<Vec<_>>();
        notifications::apply(
            &app,
            &mut store,
            "notify_auto_macros_update",
            &json!(automatic),
        );
    }
    let (action_tx, action_rx) = std::sync::mpsc::channel();
    let manual = action_tx.clone();
    app.on_trigger_macro(move |name| manual.send(name).unwrap());
    app.on_toggle_auto_macro(move |name, _| action_tx.send(name).unwrap());
    let mut buffer = vec![Rgb8Pixel::default(); 800 * 480];

    for (kind, control_x) in [("macros", 125.), ("auto_macros", 350.)] {
        app.set_dashboard_editing(true);
        app.invoke_dashboard_editor_reset();
        for (slot, card) in [
            ("slot:left-0", kind),
            ("slot:left-1", ""),
            ("slot:right-0", kind),
            ("slot:right-1", "interactions"),
        ] {
            app.invoke_dashboard_open_picker(slot.into());
            app.invoke_dashboard_select_option(card.into());
        }
        assert_eq!(app.get_edit_left_0(), kind);
        assert_eq!(app.get_edit_right_0(), kind);

        for (slot, limit, choices) in [
            ("entries:left-0", 9, &names[..]),
            ("entries:right-0", 4, &names[5..]),
        ] {
            app.invoke_dashboard_open_picker(slot.into());
            assert_eq!(app.get_dashboard_picker_limit(), limit);
            for name in choices {
                app.invoke_dashboard_select_option(name.as_str().into());
            }
            app.invoke_dashboard_apply_picker();
        }
        let selections = app.get_dashboard_macro_selections();
        assert_eq!(selections.row_data(0).unwrap().names.row_count(), 9);
        let right: Vec<_> = selections.row_data(2).unwrap().names.iter().collect();
        assert_eq!(right, ["Macro 6", "Macro 7", "Macro 8", "Macro 9"]);

        app.set_left_slot_0(kind.into());
        app.set_left_slot_1("".into());
        app.set_right_slot_0(kind.into());
        app.set_right_slot_1("interactions".into());
        app.set_dashboard_editing(false);
        slint::platform::update_timers_and_animations();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 800);
        });
        let position = LogicalPosition::new(control_x, 384.);
        app.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        app.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        assert_eq!(action_rx.try_recv().unwrap(), "Macro 9");
    }
}

#[test]
fn kiosk_pages_render_and_actions_use_the_displayed_device() {
    let window = MinimalSoftwareWindow::new(Default::default());
    let elapsed_offset = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(TestDisplay {
        window: window.clone(),
        started: Instant::now(),
        elapsed_offset: elapsed_offset.clone(),
    }))
    .unwrap();
    let app = App::new().unwrap();
    app.show().unwrap();
    window.set_size(PhysicalSize::new(800, 480));
    let mut buffer = vec![Rgb8Pixel::default(); 800 * 480];
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    let (tx, mut rx) = mpsc::unbounded_channel();
    ui_handlers::install(&app, tx);
    app.set_connection("Connected".into());
    for _ in 0..12 {
        elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(100));
        slint::platform::update_timers_and_animations();
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 800);
        });
    }
    let mut store = Store::default();
    for (method, params) in [
        (
            "notify_audio_update",
            json!({"music":{"current_volume":0.5,"pipewire_sink":true,"linked_outputs":["usb"]}}),
        ),
        (
            "notify_audio_outputs_update",
            json!({"outputs":[{"name":"usb","description":"Speakers","volume":0.8}]}),
        ),
        ("notify_macro_update", json!({"macros":{"Start Stream":{}}})),
        (
            "notify_music_update",
            json!({
                "title":"Live Session", "artist":"Streambot", "status":"playing", "shuffle":true
            }),
        ),
        (
            "notify_update_manager",
            json!({"managers":{"backend":{"update_available":true},"system":{"package_count":2}}}),
        ),
        (
            "notify_speedtest_update",
            json!({"stage":"finished","download_mbps":120.0}),
        ),
    ] {
        notifications::apply(&app, &mut store, method, &params);
    }
    assert_eq!(app.get_music_title(), "Live Session");
    assert_eq!(app.get_music_artist(), "Streambot");
    assert!(app.get_music_playing());
    app.set_routing("music".into());
    let music = app.get_audio_interfaces().row_data(0).unwrap();
    assert!(music.links.row_data(0).unwrap().linked);
    app.invoke_change_volume(music, 0.25, false);
    assert_eq!(
        rx.try_recv().unwrap(),
        (
            "set_volume".into(),
            json!({"interface":"music","volume":0.25})
        )
    );
    app.invoke_update_all();
    assert_eq!(
        rx.try_recv().unwrap(),
        ("update".into(), json!({"name":"system"}))
    );
    notifications::apply(
        &app,
        &mut store,
        "notify_update_manager",
        &json!({"managers":{"system":{"package_count":0}}}),
    );
    assert_eq!(
        rx.try_recv().unwrap(),
        ("update".into(), json!({"name":"backend"}))
    );
    assert!(app.invoke_matches("Start Stream".into(), "STREAM".into()));
    notifications::apply(
        &app,
        &mut store,
        "notify_system_info",
        &json!({
            "content": {"components": {"currentLoad": {"currentLoad": 72}, "cpuTemperature": {"main": 48},
            "memory": {"usagePercent": 83}, "swap": {"total": 100, "usage": 14}}}
        }),
    );
    notifications::apply(
        &app,
        &mut store,
        "notify_storage_update",
        &json!({
            "total": 2_000_000_000u64, "used": 1_400_000_000, "free": 600_000_000,
            "folders": {"media": 750_000_000, "webcam": 250_000_000}
        }),
    );
    notifications::apply(
        &app,
        &mut store,
        "notify_update_manager",
        &json!({
            "managers": {"system": {"updating": true, "progress": {"stage": "installing", "percent": 52,
            "package": "test-package", "package_index": 1, "package_total": 2, "package_percent": 30}}}
        }),
    );
    assert_eq!(app.get_system_stats().cpu, 72.);
    assert_eq!(app.get_system_stats().temperature, 48.);
    assert_eq!(app.get_speedtest_download(), "120.0 Mbit/s");
    assert_eq!(app.get_system_stats().ram, 83.);
    assert_eq!(app.get_system_storage().rows.row_count(), 2);
    assert_eq!(
        app.get_updates()
            .iter()
            .find(|r| r.id == "system")
            .unwrap()
            .progress,
        52.
    );
    state::models::dashboard_macros(&app, vec!["Start Stream".into()]);
    app.set_left_slot_0("macros".into());
    dashboard_editor::set_macro_selections(
        &app,
        &[Some(vec!["Start Stream".into()]), None, None, None],
    );
    app.set_dashboard_auto_macros(ModelRc::new(VecModel::from(vec![AutoMacroEntry {
        name: "Studio light".into(),
        enabled: true,
        progress: 0.55,
    }])));
    let primary = Rgb8Pixel {
        r: 0xa8,
        g: 0xc7,
        b: 0xfa,
    };
    for page in 0..5 {
        app.set_page(page);
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 800);
        });
        assert!(
            buffer.windows(2).any(|p| p[0] != p[1]),
            "page {page} is blank"
        );
        // Sample both halves of the active pill, clear of its glyph.
        let x = (236 + page * 82 - 15) as usize;
        assert_eq!(buffer[440 * 800 + x], primary, "page {page} nav top");
        assert_eq!(buffer[467 * 800 + x], primary, "page {page} nav bottom");
    }
    let (drawer_tx, drawer_rx) = std::sync::mpsc::channel();
    app.on_drawer_command(move |action, id, password| {
        drawer_tx
            .send((action.to_string(), id.to_string(), password.to_string()))
            .unwrap();
    });
    let url = "http://192.0.2.1:8105/commander";
    let qr = drawer::commander_qr(url).unwrap();
    app.set_commander_url(url.into());
    app.set_commander_qr(slint::Image::from_rgb8(
        slint::SharedPixelBuffer::clone_from_slice(qr.as_raw(), qr.width(), qr.height()),
    ));
    app.set_wifi_available(true);
    app.set_wifi_enabled(true);
    app.set_bluetooth_available(true);
    app.set_bluetooth_powered(true);
    app.set_paired_devices(ModelRc::new(VecModel::from(vec![BluetoothRow {
        id: "paired-0".into(),
        name: "Paired device 0".into(),
        kind: "SPK".into(),
        connected: true,
    }])));
    app.set_saved_wifi(ModelRc::new(VecModel::from(vec![SavedWifiRow {
        id: "profile".into(),
        name: "Saved office".into(),
        ssid: "Office".into(),
        connected: true,
    }])));
    app.set_wifi(ModelRc::new(VecModel::from(vec![
        WifiRow {
            id: "ap1".into(),
            name: "Office".into(),
            device: "wlan0".into(),
            connected: true,
            signal: 90,
            ..Default::default()
        },
        WifiRow {
            id: "ap2".into(),
            name: "Guest".into(),
            signal: 60,
            ..Default::default()
        },
        WifiRow {
            id: "ap3".into(),
            name: "Private".into(),
            secured: true,
            signal: 40,
            ..Default::default()
        },
    ])));
    let press = |x, y| {
        app.window().dispatch_event(WindowEvent::PointerPressed {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        })
    };
    let release = |x, y| {
        app.window().dispatch_event(WindowEvent::PointerReleased {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        })
    };
    let move_pointer = |x, y| {
        app.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(x, y),
        })
    };
    assert!(!app.get_dev_page_enabled());
    press(605., 450.);
    release(605., 450.);
    assert_eq!(app.get_page(), 4);

    app.set_connection("Reconnecting".into());
    let settings_dir =
        std::env::temp_dir().join(format!("streambot-dev-test-{}", std::process::id()));
    std::fs::create_dir(&settings_dir).unwrap();
    let settings_path = settings_dir.join("streambot-settings.json");
    std::fs::write(
        &settings_path,
        r#"{"language":"de","touch_wallpaper":"example.jpg"}"#,
    )
    .unwrap();
    assert!(!config::touch_dev_page(&settings_path));
    diagnostics::install(&app, settings_path.clone());
    let backtick = |modifiers, state, repeat| {
        diagnostics::handle_dev_key(
            &app,
            &settings_path,
            PhysicalKey::Code(KeyCode::Backquote),
            modifiers,
            state,
            repeat,
        )
    };
    let plain = ModifiersState::empty();
    assert_eq!(
        backtick(ModifiersState::SHIFT, ElementState::Pressed, false),
        EventResult::Propagate
    );
    assert!(!app.get_dev_page_enabled());
    assert_eq!(
        backtick(plain, ElementState::Pressed, false),
        EventResult::PreventDefault
    );
    assert!(app.get_dev_page_enabled());
    assert!(config::touch_dev_page(&settings_path));
    assert_eq!(app.get_page(), 4, "enabling Dev reveals its tab");
    backtick(plain, ElementState::Pressed, true);
    backtick(plain, ElementState::Released, false);
    assert!(
        app.get_dev_page_enabled(),
        "repeat and release do not toggle Dev"
    );
    assert_eq!(app.get_renderer_info().name, "Slint software");
    assert!(app
        .get_device_diagnostics()
        .iter()
        .any(|row| row.label == "dev_arch" && row.value == std::env::consts::ARCH));
    #[cfg(target_os = "linux")]
    {
        let first = app.invoke_sample_dev_usage(true);
        assert!(first.cpu.is_empty());
        assert!(first.memory.ends_with(" MiB"));
    }
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    let offline = buffer[..800 * 428].to_vec();
    press(605., 450.);
    release(605., 450.);
    assert_eq!(app.get_page(), 5);
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(160));
    slint::platform::update_timers_and_animations();
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    assert_ne!(&buffer[..800 * 428], offline.as_slice());
    elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(300));
    slint::platform::update_timers_and_animations();
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    assert_eq!(buffer[440 * 800 + 590], primary, "Dev nav pill is active");
    #[cfg(target_os = "linux")]
    {
        let before_sample = buffer[..800 * 428].to_vec();
        elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(1100));
        slint::platform::update_timers_and_animations();
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 800);
        });
        assert_ne!(
            &buffer[..800 * 428],
            before_sample.as_slice(),
            "Dev updates process usage while open"
        );
    }
    backtick(plain, ElementState::Pressed, false);
    slint::platform::update_timers_and_animations();
    assert!(!app.get_dev_page_enabled());
    assert_eq!(app.get_page(), 0);
    assert!(!config::touch_dev_page(&settings_path));
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(&settings_path).unwrap()).unwrap(),
        json!({"language": "de", "touch_wallpaper": "example.jpg", "touch_dev_page": false})
    );
    std::fs::write(&settings_path, "{broken").unwrap();
    backtick(plain, ElementState::Pressed, false);
    assert!(!app.get_dev_page_enabled());
    assert_eq!(std::fs::read_to_string(&settings_path).unwrap(), "{broken");
    app.set_feedback("".into());
    std::fs::remove_file(&settings_path).unwrap();
    std::fs::remove_dir(settings_dir).unwrap();
    app.set_page(0);
    for (backend_ready, connection) in [
        (false, "Backend not ready"),
        (true, "Disconnected — retrying"),
    ] {
        app.set_backend_ready(backend_ready);
        app.set_connection(connection.into());
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 800);
        });
        let nav_background = buffer[450 * 800 + 9];
        assert!(
            (434..474).all(|y| buffer[y * 800 + 58..y * 800 + 98]
                .iter()
                .all(|pixel| *pixel == nav_background)),
            "the edit pen is hidden when the connection is {connection}"
        );
        press(78., 471.);
        release(78., 471.);
        assert!(!app.get_dashboard_editing());
    }

    app.set_connection("Connected".into());
    for _ in 0..12 {
        elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(100));
        slint::platform::update_timers_and_animations();
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 800);
        });
    }

    let saved = Rc::new(std::cell::Cell::new(false));
    {
        let saved = saved.clone();
        let weak = app.as_weak();
        app.on_dashboard_save(move |_, _, _, _| {
            saved.set(true);
            weak.unwrap().set_dashboard_editing(false);
        });
    }
    press(78., 471.);
    release(78., 471.);
    assert!(app.get_dashboard_editing());
    press(78., 471.);
    release(78., 471.);
    assert!(saved.get(), "the checkmark saves the dashboard");
    assert!(!app.get_dashboard_editing());
    press(770., 471.);
    release(770., 471.);
    assert!(app.get_power_menu_open());
    app.set_power_menu_open(false);

    app.set_battery_percent(68);
    app.set_battery_charging(true);
    app.set_battery_details(BatteryDetails {
        state: 1,
        minutes: 72,
        watts: 12.5,
        health: 85,
        full_capacity: 48.2,
        design_capacity: 56.7,
        capacity_unit: "Wh".into(),
    });
    let mut history = vec![-1.0; 24];
    history[21..].copy_from_slice(&[52.0, 64.0, 68.0]);
    app.set_battery_history(ModelRc::new(VecModel::from(history)));
    app.set_power_profiles(ModelRc::new(VecModel::from(vec![
        "power-saver".into(),
        "balanced".into(),
    ])));
    app.set_active_power_profile("balanced".into());
    let (profile_tx, profile_rx) = std::sync::mpsc::channel();
    app.on_choose_power_profile(move |profile| profile_tx.send(profile).unwrap());
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    let bolt_pixels = (450..458)
        .flat_map(|y| &buffer[y * 800 + 28..y * 800 + 42])
        .filter(|&&pixel| pixel == primary)
        .count();
    assert!(
        bolt_pixels >= 14,
        "the charging bolt has a visible foreground"
    );
    press(50., 453.);
    release(50., 453.);
    assert!(
        app.get_power_details_open(),
        "tapping the battery opens its own dialog"
    );
    assert!(!app.get_power_menu_open());
    elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(300));
    slint::platform::update_timers_and_animations();
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    let energy_overview = buffer.clone();
    app.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(400., 243.),
        delta_x: 0.,
        delta_y: -180.,
    });
    press(400., 267.);
    move_pointer(400., 159.);
    release(400., 159.);
    slint::platform::update_timers_and_animations();
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    assert!(
        buffer == energy_overview,
        "the energy overview stays fixed while scrolling or dragging"
    );
    press(260., 329.);
    release(260., 329.);
    assert_eq!(profile_rx.try_recv().unwrap(), "power-saver");
    press(620., 412.);
    release(620., 412.);
    assert!(!app.get_power_details_open());
    app.set_battery_percent(-1);
    press(20., 453.);
    release(20., 453.);
    assert!(
        app.get_power_details_open(),
        "power profiles remain accessible without a battery"
    );
    assert!(!app.get_power_menu_open());
    app.set_power_details_open(false);

    app.set_page(1);
    app.set_routing("".into());
    slint::platform::update_timers_and_animations();
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    // Virtual devices are vertical strips in the left card: the top of the fader is loud.
    press(196., 165.);
    release(196., 165.);
    let slider_rpc = std::iter::from_fn(|| rx.try_recv().ok())
        .find(|(method, _)| method == "set_volume")
        .unwrap();
    assert_eq!(slider_rpc.1["interface"], "music");
    assert!(slider_rpc.1["volume"].as_f64().unwrap() > 0.60);
    // The strip's bottom button opens routing.
    press(196., 377.);
    release(196., 377.);
    assert_eq!(app.get_routing(), "music");
    app.set_routing("".into());

    // Swiping across the middle of the page does not change pages.
    press(196., 200.);
    move_pointer(260., 200.);
    move_pointer(380., 200.);
    release(380., 200.);
    press(700., 330.);
    move_pointer(650., 330.);
    move_pointer(450., 330.);
    release(450., 330.);
    assert_eq!(app.get_page(), 1, "only edge swipes change the page");
    // Swiping in from the right edge opens the next page.
    press(792., 330.);
    for x in [788., 783., 776., 740., 640., 550.] {
        move_pointer(x, 330.);
    }
    release(550., 330.);
    assert_eq!(app.get_page(), 2, "swiping left opens the next page");
    elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(400));
    slint::platform::update_timers_and_animations();

    app.set_page(2);
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    press(144., 90.);
    release(144., 90.);
    slint::platform::update_timers_and_animations();
    assert!(
        app.get_touch_keyboard_open(),
        "focusing macro search must open the keyboard"
    );

    for (language, query) in [("en", "y"), ("de", "yz")] {
        app.set_language(language.into());
        press(440., 305.);
        release(440., 305.);
        slint::platform::update_timers_and_animations();
        assert_eq!(app.get_search(), query);
    }
    app.set_touch_keyboard_symbols(true);
    press(400., 453.);
    release(400., 453.);
    slint::platform::update_timers_and_animations();
    assert_eq!(app.get_search(), "yz ");

    for _ in 0..2 {
        app.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::LeftArrow.into(),
        });
        app.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::LeftArrow.into(),
        });
    }
    for (key, query) in [
        ("ä", "yäz "),
        ("x", "yäxz "),
        ("backspace", "yäz "),
        ("`", "yä`z "),
        ("backspace", "yäz "),
    ] {
        app.invoke_keyboard_input(key.into());
        slint::platform::update_timers_and_animations();
        assert_eq!(app.get_search(), query);
    }
    assert!(
        !app.get_dev_page_enabled(),
        "touch keyboard input leaves Dev off"
    );
    app.set_touch_keyboard_symbols(false);
    app.set_language("en".into());

    app.set_page(0);
    slint::platform::update_timers_and_animations();
    assert!(
        !app.get_touch_keyboard_open(),
        "leaving the search page must dismiss the keyboard"
    );
    let (filter_tx, filter_rx) = std::sync::mpsc::channel();
    app.on_dashboard_filter(move |query| filter_tx.send(query).unwrap());
    app.set_dashboard_picker_kind("macros".into());
    app.set_dashboard_picker_open(true);
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    press(145., 114.);
    release(145., 114.);
    slint::platform::update_timers_and_animations();
    assert!(app.get_touch_keyboard_open());
    app.invoke_keyboard_input("m".into());
    slint::platform::update_timers_and_animations();
    assert_eq!(app.get_dashboard_picker_search(), "m");
    assert_eq!(filter_rx.try_recv().unwrap(), "m");
    app.set_dashboard_picker_open(false);
    slint::platform::update_timers_and_animations();

    window.draw_if_needed(|r| {
        r.render(&mut buffer, 800);
    });
    press(125., 44.);
    release(125., 44.);
    let macro_rpc = std::iter::from_fn(|| rx.try_recv().ok())
        .find(|(method, _)| method == "trigger_macro")
        .unwrap();
    assert_eq!(macro_rpc.1["macro"], "Start Stream");
    assert_eq!(
        app.get_dashboard_macro_list().row_data(0).unwrap().state,
        "loading"
    );

    app.set_updates_running(false);
    app.set_updates_checking(false);
    app.set_updating_manager("".into());
    while rx.try_recv().is_ok() {}
    press(482., 454.);
    release(482., 454.);
    assert_eq!(app.get_page(), 3);
    elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(500));
    slint::platform::update_timers_and_animations();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    let on_system_entry: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert_eq!(
        on_system_entry,
        [("speedtest".into(), json!({"action": "status"}))]
    );
    press(760., 38.);
    release(760., 38.);
    assert_eq!(rx.try_recv().unwrap(), ("update_refresh".into(), json!({})));

    let idle_speedtest = buffer.clone();
    app.set_speedtest_running(true);
    app.set_speedtest_stage("download".into());
    app.set_speedtest_download("1120.5 Mbit/s".into());
    app.set_speedtest_error("The speed test connection timed out.".into());
    slint::platform::update_timers_and_animations();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    assert!(
        (12..305).all(|y| idle_speedtest[y * 800 + 410..y * 800 + 785]
            == buffer[y * 800 + 410..y * 800 + 785]),
        "speed test status and errors must not move the Updates panel"
    );
    app.set_speedtest_running(false);
    app.set_speedtest_stage("finished".into());
    app.set_speedtest_error("".into());
    for _ in 0..2 {
        press(731., 335.);
        release(731., 335.);
    }
    let speedtest_actions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|(method, _)| method == "speedtest")
        .map(|(_, params)| params["action"].clone())
        .collect();
    assert_eq!(speedtest_actions, [json!("start")]);

    let weak = app.as_weak();
    app.on_choose_language(move |language| weak.unwrap().set_language(language));
    app.set_connection("Disconnected — retrying".into());
    app.set_page(4);
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    press(665., 106.);
    release(665., 106.);
    press(665., 197.);
    release(665., 197.);
    assert_eq!(
        app.get_language(),
        "de",
        "Settings is usable while the backend is offline"
    );
    app.set_language("en".into());

    press(92., 181.);
    release(92., 181.);
    assert_eq!(app.get_settings_section(), "network");
    assert!(app.get_network_controls_visible());
    assert!(app.get_bluetooth_controls_visible());
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    press(300., 147.);
    release(300., 147.);
    assert_eq!(
        drawer_rx.try_recv().unwrap(),
        ("wifi-disconnect".into(), "wlan0".into(), "".into())
    );
    press(300., 248.);
    release(300., 248.);
    assert_eq!(app.get_wifi_target(), "ap3");
    assert!(app.get_touch_keyboard_open());
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    app.set_wifi_password("test-password".into());
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Return.into(),
    });
    assert_eq!(
        drawer_rx.try_recv().unwrap(),
        ("wifi-connect".into(), "ap3".into(), "test-password".into())
    );
    assert!(!app.get_touch_keyboard_open());

    press(92., 232.);
    release(92., 232.);
    assert_eq!(app.get_settings_section(), "bluetooth");
    assert!(app.get_bluetooth_controls_visible());
    assert!(app.get_network_controls_visible());
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    press(685., 280.);
    release(685., 280.);
    assert_eq!(drawer_rx.try_recv().unwrap().0, "bt-scan");
    press(550., 376.);
    release(550., 376.);
    assert_eq!(
        drawer_rx.try_recv().unwrap(),
        ("bt-disconnect".into(), "paired-0".into(), "".into())
    );
    press(92., 80.);
    release(92., 80.);
    assert!(app.get_network_controls_visible() && app.get_bluetooth_controls_visible());

    app.set_connection("Connected".into());
    elapsed_offset.set(elapsed_offset.get() + Duration::from_millis(1200));
    slint::platform::update_timers_and_animations();

    press(400., 8.);
    move_pointer(400., 200.);
    release(400., 200.);
    assert!(app.get_network_drawer_open());

    // Allow the sheet to settle before testing the controls at their open positions.
    std::thread::sleep(Duration::from_millis(210));
    slint::platform::update_timers_and_animations();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    let qr_pixels = (320..390).flat_map(|y| (550..640).map(move |x| y * 800 + x));
    let white_pixels = qr_pixels
        .filter(|&index| {
            let pixel = buffer[index];
            pixel.r == 255 && pixel.g == 255 && pixel.b == 255
        })
        .count();
    assert!(white_pixels > 100, "the Web Access QR image should render");
    for (y, expected) in [
        (92., ("wifi-disconnect", "wlan0")),
        (143., ("wifi-connect", "ap2")),
    ] {
        press(125., y);
        release(125., y);
        let (action, id, password) = drawer_rx.try_recv().unwrap();
        assert_eq!(
            (action.as_str(), id.as_str(), password.as_str()),
            (expected.0, expected.1, "")
        );
    }
    press(686., 44.);
    release(686., 44.);
    assert_eq!(drawer_rx.try_recv().unwrap().0, "bt-scan");
    press(550., 130.);
    release(550., 130.);
    assert_eq!(
        drawer_rx.try_recv().unwrap(),
        ("bt-disconnect".into(), "paired-0".into(), "".into())
    );
    app.set_bluetooth_scanning(true);
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    press(550., 130.);
    release(550., 130.);
    assert_eq!(
        drawer_rx.try_recv().unwrap(),
        ("bt-disconnect".into(), "paired-0".into(), "".into())
    );
    app.set_paired_devices(ModelRc::new(VecModel::from(
        (0..8)
            .map(|index| BluetoothRow {
                id: format!("paired-{index}").into(),
                name: format!("Paired device {index}").into(),
                kind: "SPK".into(),
                connected: index == 0,
            })
            .collect::<Vec<_>>(),
    )));
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    press(550., 130.);
    release(550., 130.);
    assert_eq!(
        drawer_rx.try_recv().unwrap(),
        ("bt-disconnect".into(), "paired-0".into(), "".into())
    );
    press(746., 130.);
    release(746., 130.);
    assert_eq!(
        drawer_rx.try_recv().unwrap(),
        ("bt-remove".into(), "paired-0".into(), "".into())
    );
    app.set_bluetooth_scanning(true);
    app.set_discovered_devices(ModelRc::new(VecModel::from(vec![BluetoothRow {
        id: "discovered-1".into(),
        name: "Discovered device".into(),
        kind: "SPK".into(),
        connected: false,
    }])));
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 800);
    });
    for _ in 0..4 {
        app.window().dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(550., 225.),
            delta_x: 0.,
            delta_y: -120.,
        });
    }
    press(550., 225.);
    release(550., 225.);
    assert_eq!(
        drawer_rx.try_recv().unwrap(),
        ("bt-pair".into(), "discovered-1".into(), "".into())
    );

    press(278., 44.);
    release(278., 44.);
    press(599., 208.);
    release(599., 208.);
    assert!(drawer_rx.try_recv().is_err());
    press(574., 281.);
    release(574., 281.);
    assert_eq!(
        drawer_rx.try_recv().unwrap(),
        ("wifi-forget".into(), "profile".into(), "".into())
    );
    press(607., 301.);
    release(607., 301.);

    press(125., 194.);
    release(125., 194.);
    assert_eq!(app.get_wifi_target(), "ap3");
    assert!(app.get_touch_keyboard_open());
    app.set_wifi_target("".into());
    app.set_touch_keyboard_open(false);

    press(400., 466.);
    move_pointer(400., 300.);
    release(400., 300.);
    assert!(!app.get_network_drawer_open());
    app.hide().unwrap();
}

#[test]
fn kiosk_lock_shows_live_interactions_and_requires_the_configured_pin() {
    let window = MinimalSoftwareWindow::new(Default::default());
    let elapsed = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(TestDisplay {
        window: window.clone(),
        started: Instant::now(),
        elapsed_offset: elapsed.clone(),
    }))
    .unwrap();
    let app = App::new().unwrap();
    app.show().unwrap();
    window.set_size(PhysicalSize::new(700, 450));
    let settings_path = std::env::temp_dir().join(format!(
        "streambot-display-test-{}.json",
        std::process::id()
    ));
    config::write_settings(&settings_path, &json!({"touch_dev_page": true})).unwrap();
    let (tx, _) = mpsc::unbounded_channel();
    ui_handlers::install(&app, tx);
    app.set_language("en".into());
    let _display = display::install(&app, settings_path.clone());
    app.set_connection("Connected".into());
    app.set_page(3);

    let mut buffer = vec![Rgb8Pixel::default(); 700 * 450];
    let mut render = |advance_ms| {
        elapsed.set(elapsed.get() + Duration::from_millis(advance_ms));
        slint::platform::update_timers_and_animations();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 700);
        });
        buffer.clone()
    };
    let press_key = |key: slint::SharedString| {
        app.window()
            .dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
        app.window()
            .dispatch_event(WindowEvent::KeyReleased { text: key });
    };
    let pointer = |event| app.window().dispatch_event(event);
    let press = |x, y| {
        pointer(WindowEvent::PointerPressed {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        })
    };
    let release = |x, y| {
        pointer(WindowEvent::PointerReleased {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        })
    };
    let tap = |x, y| {
        press(x, y);
        release(x, y);
    };
    let swipe = |start_y, end_y| {
        press(350., start_y);
        pointer(WindowEvent::PointerMoved {
            position: LogicalPosition::new(350., end_y),
        });
        release(350., end_y);
    };

    render(0);
    render(1200);
    tap(32., 425.);
    assert!(
        app.get_power_details_open(),
        "energy settings are reachable without a battery or profile"
    );
    tap(15., 15.);
    assert!(!app.get_power_details_open());

    app.invoke_display_power_key();
    assert!(app.get_power_menu_open());
    render(0);
    render(300);
    tap(600., 305.);
    assert!(!app.get_power_menu_open());
    assert!(!app.get_power_details_open());

    app.invoke_display_power_key();
    render(0);
    let power_menu = render(300);
    let tile_colors = [149, 350, 551].map(|x| power_menu[180 * 700 + x]);
    assert!(
        tile_colors
            .iter()
            .enumerate()
            .all(|(index, color)| { !tile_colors[..index].contains(color) }),
        "each power action has a distinct tint"
    );
    let (power_tx, power_rx) = std::sync::mpsc::channel();
    app.on_power_action(move |action| power_tx.send(action).unwrap());
    for x in [249., 451.] {
        tap(x, 221.);
        assert!(
            power_rx.try_recv().is_err(),
            "tile gaps must not trigger actions"
        );
        assert!(app.get_power_menu_open() && !app.get_display_locked());
    }
    for (x, expected) in [
        (149., "restart-backend"),
        (350., "reboot"),
        (551., "poweroff"),
    ] {
        tap(x, 221.);
        assert_eq!(power_rx.try_recv().unwrap(), expected);
        assert!(
            !app.get_display_locked(),
            "power actions do not lock the display"
        );
    }
    tap(600., 305.);
    assert!(!app.get_power_menu_open());

    app.set_page(4);
    render(0);
    render(300);
    let settings_view = render(0);
    tap(350., 35.);
    assert!(
        app.get_touch_keyboard_open(),
        "Settings search opens the touch keyboard"
    );
    for key in ["b", "l", "u", "e", "t", "o", "o", "t", "h"] {
        app.invoke_keyboard_input(key.into());
        slint::platform::update_timers_and_animations();
    }
    assert_eq!(app.get_settings_search(), "bluetooth");
    assert_eq!(app.get_settings_section(), "bluetooth");
    let bluetooth_search_view = render(0);
    assert_ne!(
        settings_view, bluetooth_search_view,
        "search filters Settings to the matching card"
    );
    app.invoke_keyboard_input("x".into());
    slint::platform::update_timers_and_animations();
    assert_eq!(app.get_settings_search(), "bluetoothx");
    assert_eq!(
        app.get_settings_section(),
        "",
        "a query with no matching setting clears the selected section"
    );
    let no_results_view = render(0);
    assert_ne!(
        bluetooth_search_view, no_results_view,
        "no-results state is shown when nothing matches"
    );
    tap(645., 35.);
    assert_eq!(
        app.get_settings_search(),
        "",
        "the clear control restores all settings"
    );
    assert_eq!(app.get_settings_section(), "language");
    tap(350., 35.);
    for key in ["n", "e", "t", "w", "o", "r", "k"] {
        app.invoke_keyboard_input(key.into());
        slint::platform::update_timers_and_animations();
    }
    assert_eq!(
        app.get_settings_section(),
        "network",
        "search selects the first matching setting"
    );
    app.set_page(0);
    render(400);
    assert_eq!(
        app.get_settings_search(),
        "",
        "leaving Settings clears its search"
    );
    assert!(
        !app.get_touch_keyboard_open(),
        "leaving Settings dismisses the touch keyboard"
    );
    app.set_page(4);
    render(400);
    tap(90., 130.);
    assert_eq!(app.get_settings_section(), "display_settings");
    assert!(app.get_network_controls_visible());
    assert!(app.get_bluetooth_controls_visible());
    let display_view = render(0);
    tap(90., 180.);
    assert_eq!(app.get_settings_section(), "network");
    let network_view = render(0);
    assert_ne!(
        display_view, network_view,
        "the Network shortcut jumps to its card"
    );
    tap(90., 230.);
    assert_eq!(app.get_settings_section(), "bluetooth");
    assert!(app.get_network_controls_visible() && app.get_bluetooth_controls_visible());
    tap(90., 130.);
    assert_eq!(app.get_settings_section(), "display_settings");
    let display_top = render(0);
    swipe(380., 120.);
    assert_ne!(
        display_top,
        render(0),
        "Settings cards can be scrolled manually"
    );
    assert_eq!(
        app.get_settings_section(),
        "bluetooth",
        "manual scrolling updates the selected Settings section"
    );
    pointer(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(350., 225.),
        delta_x: 0.,
        delta_y: 120.,
    });
    render(0);
    assert_eq!(
        app.get_settings_section(),
        "network",
        "scrolling back through the cards updates the selected section"
    );
    tap(90., 230.);
    assert_eq!(
        app.get_settings_section(),
        "bluetooth",
        "a shortcut remains selected when its jump is clamped"
    );
    tap(90., 180.);
    assert_eq!(
        app.get_settings_section(),
        "network",
        "the Network shortcut remains selected at the same clamped position"
    );
    tap(90., 230.);
    assert_eq!(app.get_settings_section(), "bluetooth");
    pointer(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(350., 225.),
        delta_x: 0.,
        delta_y: 300.,
    });
    render(0);
    assert_eq!(
        app.get_settings_section(),
        "display_settings",
        "manual scrolling resumes after a clamped shortcut"
    );
    tap(90., 180.);
    tap(90., 130.);
    render(0);
    assert!(!app.get_display_sleep_available());
    tap(574., 152.);
    render(0);
    tap(574., 202.);
    assert_eq!(app.get_display_timeout(), 0, "Settings saves the timeout");
    assert_eq!(
        config::read_settings(&settings_path).unwrap()["touch_display_timeout"],
        0
    );
    tap(574., 152.);
    render(0);
    tap(574., 282.);
    assert_eq!(app.get_display_timeout(), 300);
    tap(574., 152.);
    press_key(Key::DownArrow.into());
    press_key(Key::Escape.into());
    assert_eq!(app.get_display_timeout(), 300);
    tap(574., 152.);
    render(0);
    press_key(Key::DownArrow.into());
    press_key(Key::Return.into());
    assert_eq!(
        app.get_display_timeout(),
        900,
        "keyboard navigation selects the next timeout"
    );
    tap(574., 152.);
    render(0);
    tap(574., 282.);
    assert_eq!(app.get_display_timeout(), 300);
    tap(620., 96.);
    assert!(
        app.get_display_locked(),
        "Settings provides the manual lock action"
    );
    app.set_display_waking(true);
    let entering = render(0);
    assert_ne!(entering, render(130), "the lock screen animates in");
    press_key(Key::Return.into());
    swipe(422., 300.);
    assert!(app.get_display_locked(), "the wake gesture must not unlock");
    assert_eq!(app.get_page(), 4);
    app.set_display_waking(false);
    tap(350., 425.);
    assert!(app.get_display_locked(), "a tap is not an unlock gesture");
    swipe(422., 398.);
    assert!(app.get_display_locked(), "short swipes settle back");
    render(300);
    swipe(422., 301.);
    assert!(
        !app.get_display_locked(),
        "a full upward swipe unlocks after waking"
    );
    let exiting = render(0);
    assert_ne!(exiting, render(300), "the lock screen animates out");
    tap(606., 241.);
    render(0);
    render(300);
    for _ in 0..2 {
        for digit in ["0", "1", "2", "3"] {
            press_key(digit.into());
        }
        press_key(Key::Return.into());
    }
    assert!(app.get_display_pin_enabled());
    let saved = config::read_settings(&settings_path).unwrap();
    assert_eq!(saved["touch_display_timeout"], 300);
    assert_eq!(saved["touch_dev_page"], true);
    assert!(saved["touch_display_pin"]["hash"].is_array());
    assert!(saved["touch_display_pin"]["salt"].is_array());
    assert!(!saved.to_string().contains("0123"));

    app.invoke_lock_display();
    render(0);
    let empty_lock = render(300);
    notifications::apply(
        &app,
        &mut Store::default(),
        "notify_interaction_queue",
        &json!({"queue": [{"name": "Live interaction", "uuid": "test-item", "state": "active"}]}),
    );
    let live_lock = render(0);
    assert!(
        empty_lock
            .as_chunks::<700>()
            .0
            .iter()
            .zip(live_lock.as_chunks::<700>().0)
            .any(|(before, after)| before[335..] != after[335..]),
        "a backend interaction must update the visible queue on the lock screen"
    );
    app.invoke_display_power_key();
    assert!(!app.get_power_menu_open());

    swipe(422., 300.);
    assert!(app.get_display_locked(), "a swipe shows the PIN pad");
    render(0);
    render(300);
    tap(350., 310.);
    for key in ["1", "2", "8"] {
        press_key(key.into());
    }
    press_key(Key::Backspace.into());
    press_key("3".into());
    press_key(Key::Return.into());
    assert!(
        !app.get_display_locked(),
        "the keypad accepts the correct PIN"
    );

    app.invoke_lock_display();
    render(300);
    app.invoke_unlock_display("9999".into());
    assert!(app.get_display_locked());
    assert!(app.get_display_pin_retry() > 0);
    app.invoke_unlock_display("0123".into());
    assert!(
        app.get_display_locked(),
        "retry delay blocks immediate guesses"
    );

    let reopened = App::new().unwrap();
    let _reopened_display = display::install(&reopened, settings_path.clone());
    assert!(
        reopened.get_display_locked(),
        "the saved PIN locks the kiosk on startup"
    );
    reopened.invoke_unlock_display("0123".into());
    assert!(
        !reopened.get_display_locked(),
        "the saved PIN still works after restart"
    );

    std::fs::remove_file(settings_path).unwrap();
}

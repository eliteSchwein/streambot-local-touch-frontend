use crate::{config, App};
use chrono::{Datelike, Local};
use ring::{
    pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::{json, Value};
use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    io,
    num::NonZeroU32,
    path::PathBuf,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
mod wayland;

const TIMEOUTS: [i32; 6] = [0, 60, 300, 900, 1800, 3600];
const DEFAULT_TIMEOUT: i32 = 900;
const PIN_ITERATIONS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();

#[derive(Debug)]
struct Pin {
    salt: [u8; 16],
    hash: [u8; 32],
}

impl Pin {
    fn new(value: &str) -> io::Result<Self> {
        let mut salt = [0; 16];
        SystemRandom::new()
            .fill(&mut salt)
            .map_err(|_| io::Error::other("Could not generate PIN salt"))?;
        let mut hash = [0; 32];
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            PIN_ITERATIONS,
            &salt,
            value.as_bytes(),
            &mut hash,
        );
        Ok(Self { salt, hash })
    }

    fn from_settings(settings: &Value) -> Option<Self> {
        let pin = &settings["touch_display_pin"];
        Some(Self {
            salt: serde_json::from_value(pin.get("salt")?.clone()).ok()?,
            hash: serde_json::from_value(pin.get("hash")?.clone()).ok()?,
        })
    }

    fn matches(&self, value: &str) -> bool {
        valid_pin(value)
            && pbkdf2::verify(
                pbkdf2::PBKDF2_HMAC_SHA256,
                PIN_ITERATIONS,
                &self.salt,
                value.as_bytes(),
                &self.hash,
            )
            .is_ok()
    }
}

fn valid_pin(value: &str) -> bool {
    (4..=8).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum Command {
    Timeout(i32),
    Wake,
    Stop,
}

pub(crate) struct Display {
    _timer: Timer,
    commands: mpsc::Sender<Command>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Display {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(crate) fn install(app: &App, path: PathBuf) -> Display {
    let settings = config::read_settings(&path).unwrap_or_default();
    let timeout = settings["touch_display_timeout"]
        .as_i64()
        .and_then(|seconds| i32::try_from(seconds).ok())
        .filter(|seconds| TIMEOUTS.contains(seconds))
        .unwrap_or(DEFAULT_TIMEOUT);
    let pin = Rc::new(RefCell::new(Pin::from_settings(&settings)));
    let retry_at = Rc::new(Cell::new(None::<Instant>));
    let failures = Cell::new(0u32);
    let (commands, requests) = mpsc::channel();

    app.set_display_timeout(timeout);
    app.set_display_pin_enabled(pin.borrow().is_some());
    app.on_display_erase_digit(|value| {
        let mut value = value.to_string();
        value.pop();
        value.into()
    });
    if app.get_display_pin_enabled() {
        lock(app);
    }

    let weak = app.as_weak();
    app.window().on_close_requested(move || {
        if weak.upgrade().is_some_and(|app| app.get_display_locked()) {
            CloseRequestResponse::KeepWindowShown
        } else {
            CloseRequestResponse::HideWindow
        }
    });

    let weak = app.as_weak();
    app.on_lock_display(move || {
        if let Some(app) = weak.upgrade() {
            lock(&app);
        }
    });

    let weak = app.as_weak();
    let request = commands.clone();
    app.on_display_power_key(move || {
        if let Some(app) = weak.upgrade() {
            if app.get_display_locked() {
                let _ = request.send(Command::Wake);
            } else {
                app.set_power_menu_open(true);
            }
        }
    });

    let weak = app.as_weak();
    let current_pin = pin.clone();
    let retry = retry_at.clone();
    app.on_unlock_display(move |value| {
        let Some(app) = weak.upgrade().filter(|app| {
            app.get_display_locked() && !app.get_display_asleep() && !app.get_display_waking()
        }) else {
            return;
        };
        let now = Instant::now();
        if retry.get().is_some_and(|until| now < until) {
            return;
        }
        if current_pin
            .borrow()
            .as_ref()
            .is_none_or(|pin| pin.matches(&value))
        {
            failures.set(0);
            retry.set(None);
            app.set_display_pin_retry(0);
            app.set_display_locked(false);
        } else {
            failures.set(failures.get().saturating_add(1));
            let delay = 1u64 << failures.get().min(5);
            retry.set(Some(Instant::now() + Duration::from_secs(delay)));
            app.set_display_pin_retry(delay as i32);
        }
    });

    let weak = app.as_weak();
    let request = commands.clone();
    let settings_path = path.clone();
    app.on_choose_display_timeout(move |timeout| {
        if !TIMEOUTS.contains(&timeout) {
            return;
        }
        let Some(app) = weak.upgrade().filter(|app| !app.get_display_locked()) else {
            return;
        };
        let result = config::read_settings(&settings_path).and_then(|mut data| {
            data["touch_display_timeout"] = json!(timeout);
            config::write_settings(&settings_path, &data)
        });
        if saved(&app, result) {
            app.set_display_timeout(timeout);
            let _ = request.send(Command::Timeout(timeout));
        }
    });

    let weak = app.as_weak();
    app.on_save_display_pin(move |value| {
        let Some(app) = weak.upgrade().filter(|app| !app.get_display_locked()) else {
            return;
        };
        if !value.is_empty() && !valid_pin(&value) {
            return;
        }
        let result = (|| {
            let mut data = config::read_settings(&path)?;
            let updated = if value.is_empty() {
                None
            } else {
                Some(Pin::new(&value)?)
            };
            data["touch_display_pin"] = updated.as_ref().map_or(
                Value::Null,
                |pin| json!({"salt": pin.salt, "hash": pin.hash}),
            );
            config::write_settings(&path, &data)?;
            Ok(updated)
        })();
        match result {
            Ok(updated) => {
                app.set_display_pin_enabled(updated.is_some());
                *pin.borrow_mut() = updated;
                app.set_display_settings_error(false);
            }
            Err(error) => {
                saved(&app, Err(error));
            }
        }
    });

    let timer = Timer::default();
    let weak = app.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        let Some(app) = weak.upgrade().filter(|app| app.get_display_locked()) else {
            return;
        };
        update_clock(&app);
        let remaining = retry_at.get().map_or(0, |until| {
            until
                .saturating_duration_since(Instant::now())
                .as_millis()
                .div_ceil(1000) as i32
        });
        app.set_display_pin_retry(remaining);
    });

    #[cfg(target_os = "linux")]
    let worker = wayland::start(app.as_weak(), requests, timeout);
    #[cfg(not(target_os = "linux"))]
    let worker = {
        drop(requests);
        None
    };

    Display {
        _timer: timer,
        commands,
        worker,
    }
}

fn saved(app: &App, result: io::Result<()>) -> bool {
    app.set_display_settings_error(result.is_err());
    if let Err(error) = &result {
        eprintln!("Could not save display settings: {error}");
    }
    result.is_ok()
}

fn lock(app: &App) {
    if app.get_display_locked() {
        return;
    }
    app.set_power_menu_open(false);
    app.set_power_details_open(false);
    app.set_display_settings_open(false);
    app.set_display_settings_error(false);
    app.set_network_drawer_open(false);
    app.set_dashboard_picker_open(false);
    app.set_touch_keyboard_open(false);
    app.set_routing("".into());
    app.set_osd_visible(false);
    update_clock(app);
    app.set_display_locked(true);
}

fn update_clock(app: &App) {
    let now = Local::now();
    if app.get_language() == "de" {
        let days = [
            "Montag",
            "Dienstag",
            "Mittwoch",
            "Donnerstag",
            "Freitag",
            "Samstag",
            "Sonntag",
        ];
        let weekday = days[now.weekday().num_days_from_monday() as usize];
        app.set_display_date(format!("{weekday}, {}", now.format("%d.%m.%Y")).into());
    } else {
        app.set_display_date(now.format("%A, %B %-d").to_string().into());
    }
    app.set_display_time(now.format("%H:%M").to_string().into());
}

#[cfg(target_os = "linux")]
fn wake(app: App) {
    app.set_display_waking(true);
    app.set_display_asleep(false);
    let weak = app.as_weak();
    Timer::single_shot(Duration::from_millis(650), move || {
        if let Some(app) = weak.upgrade() {
            app.set_display_waking(false);
        }
    });
}

use super::{lock, wake, Command};
use crate::{ui_bridge::ui_event, App};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use std::{
    io,
    sync::mpsc::{Receiver, TryRecvError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use wayland_client::{
    backend::ObjectId,
    delegate_noop,
    globals::{registry_queue_init, GlobalList, GlobalListContents},
    protocol::{wl_output::WlOutput, wl_registry, wl_seat::WlSeat},
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use wayland_protocols_wlr::output_power_management::v1::client::{
    zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
    zwlr_output_power_v1::{self, Mode, ZwlrOutputPowerV1},
};

type DisplayError = Box<dyn std::error::Error>;

pub(super) fn start(
    app: slint::Weak<App>,
    commands: Receiver<Command>,
    timeout: i32,
) -> Option<JoinHandle<()>> {
    // An inherited WAYLAND_SOCKET is reserved for the window's connection.
    if cfg!(test)
        || std::env::var_os("WAYLAND_DISPLAY").is_none()
        || std::env::var_os("WAYLAND_SOCKET").is_some()
    {
        return None;
    }
    Some(thread::spawn(move || {
        if let Err(error) = run(&app, commands, timeout) {
            eprintln!("Display sleep unavailable: {error}");
            ui_event(&app, |app| {
                app.set_display_sleep_available(false);
                wake(app);
            });
        }
    }))
}

fn run(
    app: &slint::Weak<App>,
    commands: Receiver<Command>,
    mut timeout: i32,
) -> Result<(), DisplayError> {
    let mut display = WaylandDisplay::connect(&Connection::connect_to_env()?)?;
    // Restore output power following a previous kiosk exit with the display off.
    display.set_mode(Mode::On)?;
    display.watch_idle(timeout);
    ui_event(app, |app| app.set_display_sleep_available(true));

    let mut asleep = false;
    let mut wake_requested = false;
    let mut next_wake = Instant::now();
    let mut supported = true;
    loop {
        match commands.try_recv() {
            Ok(Command::Stop) | Err(TryRecvError::Disconnected) => {
                if asleep {
                    display.set_mode(Mode::On)?;
                }
                return Ok(());
            }
            Ok(Command::Timeout(seconds)) => {
                timeout = seconds;
                if !asleep {
                    display.watch_idle(timeout);
                }
            }
            Ok(Command::Wake) => wake_requested |= asleep,
            Err(TryRecvError::Empty) => (),
        }

        display.poll_events(if asleep { 60 } else { 125 })?;
        let now = Instant::now();
        if asleep {
            wake_requested |= !display.state.idle || display.state.seat_removed;
            if wake_requested && now >= next_wake {
                match display.set_mode(Mode::On) {
                    Ok(()) => {
                        asleep = false;
                        wake_requested = false;
                        if supported && !display.state.seat_removed {
                            display.watch_idle(timeout);
                        }
                        ui_event(app, wake);
                    }
                    Err(error) => {
                        eprintln!("Could not restore display power: {error}");
                        next_wake = now + Duration::from_secs(1);
                    }
                }
            }
        } else if display.state.seat_removed {
            return Err(io::Error::other("the Wayland input seat was removed").into());
        } else if supported && display.state.idle {
            ui_event(app, |app| {
                lock(&app);
                app.set_display_asleep(true);
            });
            asleep = true;
            if let Err(error) = display.set_mode(Mode::Off) {
                // A failed request can still turn off some of the outputs.
                eprintln!("Could not turn off display: {error}");
                supported = false;
                wake_requested = true;
                next_wake = Instant::now();
                ui_event(app, |app| {
                    app.set_display_sleep_available(false);
                    app.set_display_sleep_error(true);
                });
            }
        }
    }
}

struct WaylandDisplay {
    globals: GlobalList,
    queue: EventQueue<DisplayEvents>,
    power_manager: ZwlrOutputPowerManagerV1,
    idle_notifier: ExtIdleNotifierV1,
    seat: WlSeat,
    idle_notification: Option<ExtIdleNotificationV1>,
    state: DisplayEvents,
}

impl WaylandDisplay {
    fn connect(conn: &Connection) -> Result<Self, DisplayError> {
        let (globals, queue) = registry_queue_init(conn)?;
        let qh = queue.handle();
        let power_manager = globals.bind(&qh, 1..=1, ()).map_err(|error| {
            io::Error::other(format!(
                "Wayland output power control is unavailable: {error}"
            ))
        })?;
        let idle_notifier = globals.bind(&qh, 1..=1, ()).map_err(|error| {
            io::Error::other(format!(
                "Wayland idle notifications are unavailable: {error}"
            ))
        })?;
        let seat_name = globals
            .contents()
            .with_list(|globals| {
                globals
                    .iter()
                    .find(|global| global.interface == "wl_seat")
                    .map(|global| global.name)
            })
            .ok_or_else(|| {
                io::Error::other("the compositor did not expose a Wayland input seat")
            })?;
        let seat = globals.registry().bind(seat_name, 1, &qh, ());
        Ok(Self {
            globals,
            queue,
            power_manager,
            idle_notifier,
            seat,
            idle_notification: None,
            state: DisplayEvents {
                seat_name,
                ..DisplayEvents::default()
            },
        })
    }

    fn watch_idle(&mut self, timeout: i32) {
        if let Some(notification) = self.idle_notification.take() {
            notification.destroy();
        }
        self.state.idle = false;
        self.idle_notification = (timeout > 0).then(|| {
            self.idle_notifier.get_idle_notification(
                timeout as u32 * 1000,
                &self.seat,
                &self.queue.handle(),
                (),
            )
        });
        self.state.notification = self.idle_notification.as_ref().map(Proxy::id);
    }

    fn poll_events(&mut self, milliseconds: i64) -> Result<(), DisplayError> {
        self.queue.dispatch_pending(&mut self.state)?;
        self.queue.flush()?;
        if let Some(read) = self.queue.prepare_read() {
            let timeout = Timespec {
                tv_sec: milliseconds / 1000,
                tv_nsec: milliseconds % 1000 * 1_000_000,
            };
            let mut socket = [PollFd::from_borrowed_fd(
                read.connection_fd(),
                PollFlags::IN,
            )];
            match poll(&mut socket, Some(&timeout)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => (),
                Ok(_) => {
                    read.read()?;
                }
                Err(error) => return Err(error.into()),
            }
        }
        self.queue.dispatch_pending(&mut self.state)?;
        Ok(())
    }

    fn set_mode(&mut self, mode: Mode) -> Result<(), DisplayError> {
        let qh = self.queue.handle();
        // Refresh the registry before binding so outputs connected since the last sleep are included.
        self.queue.roundtrip(&mut self.state)?;
        let outputs = self.globals.contents().with_list(|globals| {
            globals
                .iter()
                .filter(|global| global.interface == "wl_output" && global.version >= 3)
                .map(|global| {
                    self.globals
                        .registry()
                        .bind::<WlOutput, _, _>(global.name, 3, &qh, ())
                })
                .collect::<Vec<_>>()
        });
        let handles: Vec<_> = outputs
            .iter()
            .enumerate()
            .map(|(index, output)| self.power_manager.get_output_power(output, &qh, index))
            .collect();
        self.state.modes = vec![None; handles.len()];
        self.queue.roundtrip(&mut self.state)?;
        let controlled = self
            .state
            .modes
            .iter()
            .filter(|current| current.is_some())
            .count();
        for (handle, current) in handles.iter().zip(&self.state.modes) {
            if current.is_some_and(|current| current != mode) {
                handle.set_mode(mode);
            }
        }
        self.queue.roundtrip(&mut self.state)?;
        // A compositor can report the new mode after the display backend finishes its commit.
        let until = Instant::now() + Duration::from_millis(300);
        while controlled > 0 && !self.state.confirmed(mode, controlled) && Instant::now() < until {
            self.poll_events(30)?;
        }
        let confirmed = self.state.confirmed(mode, controlled);
        for handle in handles {
            handle.destroy();
        }
        for output in outputs {
            output.release();
        }
        self.queue.flush()?;
        if !confirmed {
            return Err(io::Error::other("compositor did not confirm output power mode").into());
        }
        Ok(())
    }
}

#[derive(Default)]
struct DisplayEvents {
    seat_name: u32,
    seat_removed: bool,
    notification: Option<ObjectId>,
    idle: bool,
    modes: Vec<Option<Mode>>,
}

impl DisplayEvents {
    fn confirmed(&self, mode: Mode, controlled: usize) -> bool {
        let modes = self.modes.iter().flatten();
        if mode == Mode::Off {
            controlled > 0 && modes.filter(|&&current| current == mode).count() == controlled
        } else {
            self.modes.contains(&Some(Mode::On)) && !self.modes.contains(&Some(Mode::Off))
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for DisplayEvents {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::GlobalRemove { name } = event {
            state.seat_removed |= name == state.seat_name;
        }
    }
}

delegate_noop!(DisplayEvents: ignore WlOutput);
delegate_noop!(DisplayEvents: ignore WlSeat);
delegate_noop!(DisplayEvents: ignore ExtIdleNotifierV1);
delegate_noop!(DisplayEvents: ignore ZwlrOutputPowerManagerV1);

impl Dispatch<ExtIdleNotificationV1, ()> for DisplayEvents {
    fn event(
        state: &mut Self,
        proxy: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.notification.as_ref() == Some(&proxy.id()) {
            match event {
                ext_idle_notification_v1::Event::Idled => state.idle = true,
                ext_idle_notification_v1::Event::Resumed => state.idle = false,
                _ => (),
            }
        }
    }
}

impl Dispatch<ZwlrOutputPowerV1, usize> for DisplayEvents {
    fn event(
        state: &mut Self,
        _: &ZwlrOutputPowerV1,
        event: zwlr_output_power_v1::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.modes[*index] = match event {
            zwlr_output_power_v1::Event::Mode {
                mode: WEnum::Value(mode),
            } => Some(mode),
            _ => None,
        };
    }
}

#[cfg(test)]
mod tests;

use super::*;
use std::{
    collections::HashMap,
    io::{Read, Write},
    os::unix::net::UnixStream,
};

#[test]
#[ignore = "requires permission to exchange Wayland messages over a Unix socket pair"]
fn wayland_idle_subscription_powers_down_and_keeps_resume_events_during_dpms() {
    let (client, server) = UnixStream::pair().unwrap();
    let server = thread::spawn(move || compositor(server));

    let connection = Connection::from_socket(client).unwrap();
    let mut display = WaylandDisplay::connect(&connection).unwrap();
    display.set_mode(Mode::On).unwrap();
    display.watch_idle(60);
    display.queue.roundtrip(&mut display.state).unwrap();
    assert!(display.state.idle);

    display.set_mode(Mode::Off).unwrap();
    assert!(
        !display.state.idle,
        "activity received during DPMS must wake the display"
    );
    display.set_mode(Mode::On).unwrap();

    display.watch_idle(0);
    display.queue.roundtrip(&mut display.state).unwrap();
    assert!(display.state.notification.is_none());
    drop(display);
    drop(connection);
    assert_eq!(
        server.join().unwrap(),
        vec![Mode::Off as u32, Mode::On as u32]
    );
}

// Only the requests used by WaylandDisplay are implemented, over a connected
// socket so the test never changes the monitors in the user's Wayland session.
fn compositor(mut socket: UnixStream) -> Vec<u32> {
    const SEAT: u32 = 1;
    const NOTIFIER: u32 = 2;
    const POWER_MANAGER: u32 = 3;
    const OUTPUT: u32 = 4;
    const NOTIFICATION: u32 = 5;
    const POWER_CONTROL: u32 = 6;
    let mut objects = HashMap::new();
    let mut notification = None;
    let mut mode = Mode::On as u32;
    let mut changes = Vec::new();
    let mut header = [0; 8];
    loop {
        match socket.read_exact(&mut header) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return changes,
            Err(error) => panic!("read Wayland request: {error}"),
        }
        let object = u32::from_ne_bytes(header[..4].try_into().unwrap());
        let descriptor = u32::from_ne_bytes(header[4..].try_into().unwrap());
        let opcode = descriptor & 0xffff;
        let mut bytes = vec![0; ((descriptor >> 16) - 8) as usize];
        socket.read_exact(&mut bytes).unwrap();
        let args: Vec<_> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_ne_bytes(*word))
            .collect();
        match (object, opcode, objects.get(&object)) {
            (1, 0, _) => {
                event(&mut socket, args[0], 0, &[0]);
                event(&mut socket, 1, 1, &[args[0]]);
            }
            (1, 1, _) => {
                let registry = args[0];
                objects.insert(registry, 0);
                for (id, interface, version) in [
                    (SEAT, "wl_seat", 1),
                    (NOTIFIER, "ext_idle_notifier_v1", 1),
                    (POWER_MANAGER, "zwlr_output_power_manager_v1", 1),
                    (OUTPUT, "wl_output", 4),
                ] {
                    let mut global = vec![id, interface.len() as u32 + 1];
                    let mut name = interface.as_bytes().to_vec();
                    name.resize((name.len() + 1).next_multiple_of(4), 0);
                    global.extend(
                        name.as_chunks::<4>()
                            .0
                            .iter()
                            .map(|word| u32::from_ne_bytes(*word)),
                    );
                    global.push(version);
                    event(&mut socket, registry, 0, &global);
                }
            }
            (_, 0, Some(0)) => {
                objects.insert(*args.last().unwrap(), args[0]);
            }
            (_, 1, Some(&NOTIFIER)) => {
                assert_eq!(args[1], 60_000);
                assert_eq!(objects.get(&args[2]), Some(&SEAT));
                let id = args[0];
                objects.insert(id, NOTIFICATION);
                notification = Some(id);
                event(&mut socket, id, 0, &[]);
            }
            (_, 0, Some(&POWER_MANAGER)) => {
                objects.insert(args[0], POWER_CONTROL);
                event(&mut socket, args[0], 0, &[mode]);
            }
            (_, 0, Some(&POWER_CONTROL)) => {
                mode = args[0];
                changes.push(mode);
                if mode == Mode::Off as u32 {
                    event(&mut socket, notification.unwrap(), 1, &[]);
                }
                event(&mut socket, object, 0, &[mode]);
            }
            (_, 0, Some(&OUTPUT | &NOTIFICATION)) | (_, 1, Some(&POWER_CONTROL)) => {
                objects.remove(&object);
                event(&mut socket, 1, 1, &[object]);
            }
            _ => panic!("unexpected Wayland request {object}.{opcode} {args:?}"),
        }
    }
}

fn event(socket: &mut UnixStream, object: u32, opcode: u32, args: &[u32]) {
    let descriptor = (((args.len() + 2) * 4) as u32) << 16 | opcode;
    let bytes: Vec<_> = [object, descriptor]
        .into_iter()
        .chain(args.iter().copied())
        .flat_map(u32::to_ne_bytes)
        .collect();
    socket.write_all(&bytes).unwrap();
}

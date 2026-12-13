//! MIDI controller input on macOS, whose webview has no Web MIDI. CoreMIDI is
//! called directly. This only listens: each three-byte channel message is handed
//! to the screen, which treats it exactly as it treats Web MIDI. Nothing is sent
//! to a device, and nothing here reaches the station by any other way.

use std::ffi::{c_char, c_void};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Message([u8; 3]),
    /// A source went away; a held pedal cannot report that it was let go.
    Unplugged,
}

type Ref = u32;
type CfString = *const c_void;
type ReadProc = extern "C" fn(*const u8, *mut c_void, *mut c_void);
type NotifyProc = extern "C" fn(*const i32, *mut c_void);

const UTF8: u32 = 0x0800_0100;
const SETUP_CHANGED: i32 = 1;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(alloc: *const c_void, text: *const c_char, encoding: u32) -> CfString;
    fn CFRelease(object: *const c_void);
}

#[link(name = "CoreMIDI", kind = "framework")]
extern "C" {
    fn MIDIClientCreate(name: CfString, notify: NotifyProc, context: *mut c_void, out: *mut Ref) -> i32;
    fn MIDIInputPortCreate(
        client: Ref,
        name: CfString,
        read: ReadProc,
        context: *mut c_void,
        out: *mut Ref,
    ) -> i32;
    fn MIDIGetNumberOfSources() -> usize;
    fn MIDIGetSource(index: usize) -> Ref;
    fn MIDIPortConnectSource(port: Ref, source: Ref, context: *mut c_void) -> i32;
    fn MIDIPortDisconnectSource(port: Ref, source: Ref) -> i32;
}

struct State {
    port: Ref,
    connected: Vec<Ref>,
    listening: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();

/// The channel messages in one packet. System messages are passed over, and so
/// are the two-byte program change and channel pressure, which nothing binds.
fn messages(data: &[u8], mut found: impl FnMut([u8; 3])) {
    let mut status = 0;
    let mut first = None;
    for &byte in data {
        match byte {
            // Real-time bytes may arrive inside another message.
            0xf8.. => {}
            0x80..=0xef => (status, first) = (byte, None),
            0xf0..=0xf7 => (status, first) = (0, None),
            _ if status == 0 || (0xc0..0xe0).contains(&status) => {}
            _ => match first.take() {
                None => first = Some(byte),
                Some(a) => found([status, a, byte]),
            },
        }
    }
}

/// Walks a `MIDIPacketList`: a count, then packets of an 8-byte time, a 2-byte
/// length and the data, packed to 4 bytes.
///
/// # Safety
/// `list` must point at a well-formed list.
unsafe fn packets(list: *const u8, mut found: impl FnMut([u8; 3])) {
    let count = list.cast::<u32>().read_unaligned();
    let mut packet = list.add(4);
    for _ in 0..count {
        let length = usize::from(packet.add(8).cast::<u16>().read_unaligned());
        messages(std::slice::from_raw_parts(packet.add(10), length), &mut found);
        let end = packet.add(10 + length);
        // Apple silicon aligns the next packet; Intel does not.
        packet = if cfg!(target_arch = "aarch64") { end.add(end.align_offset(4)) } else { end };
    }
}

extern "C" fn read(list: *const u8, _: *mut c_void, _: *mut c_void) {
    let Some(events) = EVENTS.get() else { return };
    // SAFETY: CoreMIDI passes a well-formed list, valid for this call.
    unsafe {
        packets(list, |m| {
            let _ = events.send(Event::Message(m));
        })
    }
}

/// Called on the main thread when devices come or go.
extern "C" fn changed(notification: *const i32, _: *mut c_void) {
    // SAFETY: the notification starts with its 32-bit message number.
    if unsafe { notification.read() } == SETUP_CHANGED {
        if let Ok(mut state) = STATE.lock() {
            if let Some(state) = state.as_mut() {
                state.connect();
            }
        }
    }
}

impl State {
    /// Listens to the sources there are now, or to none.
    fn connect(&mut self) {
        // SAFETY: plain queries of CoreMIDI's object list.
        let present: Vec<Ref> = if self.listening {
            unsafe { (0..MIDIGetNumberOfSources()).map(|i| MIDIGetSource(i)).filter(|&s| s != 0).collect() }
        } else {
            Vec::new()
        };
        let mut gone = false;
        self.connected.retain(|&source| {
            let keep = present.contains(&source);
            if !keep {
                // SAFETY: a port and source CoreMIDI gave us; a vanished one is only an error code.
                unsafe { MIDIPortDisconnectSource(self.port, source) };
                gone = true;
            }
            keep
        });
        for source in present {
            // SAFETY: as above; the context is unused.
            if !self.connected.contains(&source)
                && unsafe { MIDIPortConnectSource(self.port, source, std::ptr::null_mut()) } == 0
            {
                self.connected.push(source);
            }
        }
        if let (true, Some(events)) = (gone, EVENTS.get()) {
            let _ = events.send(Event::Unplugged);
        }
    }
}

fn cf(text: &std::ffi::CStr) -> CfString {
    // SAFETY: a NUL-terminated UTF-8 string and the default allocator.
    unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr(), UTF8) }
}

/// A CoreMIDI client with one input port that delivers to [`read`].
fn open() -> Result<(Ref, Ref), String> {
    let (mut client, mut port) = (0, 0);
    let (name, input) = (cf(c"ShackStack"), cf(c"Controllers"));
    // SAFETY: the strings live until released below; the outputs are locals.
    let status = unsafe {
        let mut status = MIDIClientCreate(name, changed, std::ptr::null_mut(), &mut client);
        if status == 0 {
            status = MIDIInputPortCreate(client, input, read, std::ptr::null_mut(), &mut port);
        }
        CFRelease(name);
        CFRelease(input);
        status
    };
    if status == 0 {
        Ok((client, port))
    } else {
        Err(format!("CoreMIDI could not be opened (error {status})."))
    }
}

/// Turns listening on or off. Call on the main thread, where CoreMIDI then
/// reports devices coming and going. `deliver` is used from the first call on.
pub fn listen(on: bool, deliver: impl Fn(Event) + Send + 'static) -> Result<(), String> {
    EVENTS.get_or_init(|| {
        let (send, receive) = channel();
        std::thread::spawn(move || receive.into_iter().for_each(deliver));
        send
    });
    let mut state = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if state.is_none() {
        if !on {
            return Ok(());
        }
        let (_, port) = open()?;
        *state = Some(State { port, connected: Vec::new(), listening: false });
    }
    if let Some(state) = state.as_mut() {
        state.listening = on;
        state.connect();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(data: &[u8]) -> Vec<[u8; 3]> {
        let mut out = Vec::new();
        messages(data, |m| out.push(m));
        out
    }

    #[test]
    fn channel_messages_are_picked_out_of_a_packet() {
        assert_eq!(found(&[0x90, 60, 100, 0xf8, 0x80, 60, 0]), [[0x90, 60, 100], [0x80, 60, 0]]);
        assert_eq!(found(&[0xb0, 7, 0xfe, 90, 8, 1]), [[0xb0, 7, 90], [0xb0, 8, 1]], "running status");
        assert_eq!(found(&[0xc0, 5, 0xf0, 1, 2, 3, 0xf7, 4, 5, 0xe1, 1, 2]), [[0xe1, 1, 2]]);
        assert!(found(&[60, 100, 0x90, 60]).is_empty());
    }

    #[repr(C, align(4))]
    struct List([u8; 64]);

    /// Two packets, the first of an odd length so that alignment matters.
    fn two_packets() -> List {
        let mut list = List([0; 64]);
        list.0[..4].copy_from_slice(&2u32.to_ne_bytes());
        let mut at = 4;
        for data in [&[0x90u8, 1, 2][..], &[0xb0, 3, 4]] {
            list.0[at + 8..at + 10].copy_from_slice(&(data.len() as u16).to_ne_bytes());
            list.0[at + 10..at + 10 + data.len()].copy_from_slice(data);
            at += 10 + data.len();
            if cfg!(target_arch = "aarch64") {
                at = at.next_multiple_of(4);
            }
        }
        list
    }

    #[test]
    fn a_packet_list_is_walked() {
        let list = two_packets();
        let mut out = Vec::new();
        // SAFETY: the list built above.
        unsafe { packets(list.0.as_ptr(), |m| out.push(m)) };
        assert_eq!(out, [[0x90, 1, 2], [0xb0, 3, 4]]);
    }

    /// The real CoreMIDI calls, with a source that exists only in this process;
    /// no device is connected to.
    #[test]
    fn a_virtual_source_is_heard() {
        #[link(name = "CoreMIDI", kind = "framework")]
        extern "C" {
            fn MIDISourceCreate(client: Ref, name: CfString, out: *mut Ref) -> i32;
            fn MIDIReceived(source: Ref, list: *const u8) -> i32;
            fn MIDIEndpointDispose(endpoint: Ref) -> i32;
        }
        let (send, receive) = channel();
        EVENTS.set(send).expect("no other test listens");
        let (client, port) = open().unwrap();
        let mut source = 0;
        // SAFETY: handles from CoreMIDI; the list is well formed.
        unsafe {
            assert_eq!(MIDISourceCreate(client, cf(c"ShackStack test"), &mut source), 0);
            assert_eq!(MIDIPortConnectSource(port, source, std::ptr::null_mut()), 0);
            assert_eq!(MIDIReceived(source, two_packets().0.as_ptr()), 0);
        }
        let wait = std::time::Duration::from_secs(5);
        assert_eq!(receive.recv_timeout(wait), Ok(Event::Message([0x90, 1, 2])));
        assert_eq!(receive.recv_timeout(wait), Ok(Event::Message([0xb0, 3, 4])));
        // SAFETY: the endpoint created above.
        unsafe { MIDIEndpointDispose(source) };
    }
}

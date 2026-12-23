// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Connection to the GNU debugger on another computer.
//!
//! After [`init_gecko`] or `init_network`, crashes and breakpoints stop the program
//! and wait for the debugger. Without a debugger, crashes show their screen as
//! usual.

use alloc::boxed::Box;
use core::num::NonZeroU32;

#[cfg(not(feature = "wii"))]
pub use ogc_debug::DEFAULT_PORT;
#[cfg(target_arch = "powerpc")]
pub use ogc_debug::breakpoint;
use ogc_debug::{Connection, GeckoConnection, GeckoPort, Stub, Target, ThreadId};
use ogc_hw::cache;
use ogc_hw::context::Context;
use ogc_hw::interrupt::IrqCell;
use ogc_hw::mem;

use crate::exi::{self, Channel, Device, Speed};
use crate::kernel;

struct Port(Channel);

impl GeckoPort for Port {
    fn exchange(&mut self, command: u16) -> Option<u16> {
        let mut bus = exi::try_lock(self.0, Device::Zero)?;
        let mut data = command.to_be_bytes();
        bus.select(Speed::Mhz32)?.exchange(&mut data);
        Some(u16::from_be_bytes(data))
    }
}

/// Serves the debugger and returns whether the program can continue. Programs
/// without a debugger do not contain its code, because only the functions that
/// start it refer to it.
type Debugger = Box<dyn FnMut(u32, &mut Context) -> bool + Send>;

static DEBUGGER: IrqCell<Option<Debugger>> = IrqCell::new(None);

/// Lets a debugger connect through the USB Gecko in a slot.
#[doc(alias = "DEBUG_Init")]
pub fn init_gecko(slot: Channel) {
    install(GeckoConnection::new(Port(slot)));
}

/// Lets a debugger connect to a port through the broadband adapter. The program
/// cannot use the adapter itself then.
#[cfg(not(feature = "wii"))]
pub fn init_network(addresses: ogc_lwip::Addresses, port: u16) -> Result<(), ogc_lwip::Error> {
    use crate::bba;

    let adapter = bba::Port::take().ok_or(ogc_lwip::Error::Interface)?;
    let (adapter, random) = bba::open(adapter)?;
    let connection = ogc_debug::TcpConnection::new(adapter, bba::Uptime, random, addresses, port)?;
    install(connection);
    Ok(())
}

fn install(connection: impl Connection + Send + 'static) {
    let mut stub = Box::new(Stub::new(connection));
    let debugger: Debugger =
        Box::new(move |exception, context| stub.handle(&mut Program, exception, context).is_ok());
    let former = DEBUGGER.with(|d| d.replace(debugger));
    drop(former);
}

/// Serves the debugger after an exception. Returns whether the program can
/// continue.
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn handle(exception: u32, context: &mut Context) -> bool {
    // A crash of the debugger itself finds none and shows the usual screen.
    let Some(mut debugger) = DEBUGGER.with(Option::take) else {
        return false;
    };
    let is_served = debugger(exception, context);
    DEBUGGER.with(|d| *d = Some(debugger));
    is_served
}

/// This program while it stands still.
struct Program;

/// Whether an address range is main memory.
fn is_memory(address: u32, len: u32) -> bool {
    let is_mapped = matches!(address >> 28, 0x8 | 0x9 | 0xc | 0xd);
    let start = mem::virtual_to_physical(address);
    let fits = |base: u32, size: u32| {
        start
            .checked_sub(base)
            .is_some_and(|offset| offset <= size && len <= size - offset)
    };
    is_mapped
        && (fits(mem::MEM1, mem::MEM1_SIZE)
            || cfg!(feature = "wii") && fits(mem::MEM2, mem::MEM2_SIZE))
}

/// Whether an address range belongs to the hardware. The pipe to the graphics
/// processor behind it can only be written.
fn is_hardware(address: u32, len: u32) -> bool {
    const SIZE: u32 = 0x8000;
    let bases = [0xcc00_0000, 0xcd00_0000];
    let count = if cfg!(feature = "wii") { 2 } else { 1 };
    bases[..count].iter().any(|base| {
        address
            .checked_sub(*base)
            .is_some_and(|offset| offset <= SIZE && len <= SIZE - offset)
    })
}

/// Reads a value from an aligned address of memory or of the hardware.
fn read<T>(address: u32) -> T {
    // SAFETY: the callers check that something answers there. The program that owns
    // it stands still.
    #[allow(unsafe_code)]
    unsafe {
        core::ptr::with_exposed_provenance::<T>(address as usize).read_volatile()
    }
}

fn id_of(slot: usize) -> Option<ThreadId> {
    NonZeroU32::new(slot as u32 + 1).map(ThreadId)
}

fn slot_of(id: ThreadId) -> usize {
    id.0.get() as usize - 1
}

impl Target for Program {
    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> bool {
        let len = data.len() as u32;
        if !is_memory(address, len) && !is_hardware(address, len) {
            return false;
        }
        // Many registers only answer to accesses of their own size.
        match len {
            2 if address.is_multiple_of(2) => {
                data.copy_from_slice(&read::<u16>(address).to_ne_bytes());
            }
            4 if address.is_multiple_of(4) => {
                data.copy_from_slice(&read::<u32>(address).to_ne_bytes());
            }
            _ => {
                for (address, byte) in (address..).zip(data) {
                    *byte = read(address);
                }
            }
        }
        true
    }

    fn replace_instruction(&mut self, address: u32, instruction: u32) -> Option<u32> {
        if !is_memory(address, 4) || !address.is_multiple_of(4) {
            return None;
        }
        let place = core::ptr::with_exposed_provenance_mut::<u32>(address as usize);
        // SAFETY: this is aligned memory, and the program that owns it stands
        // still. The debugger only asks for places with instructions, and puts the
        // former one back.
        #[allow(unsafe_code)]
        let former = unsafe { place.replace(instruction) };
        cache::store(address as usize, 4);
        cache::invalidate_instructions(address as usize, 4);
        Some(former)
    }

    fn current_thread(&self) -> ThreadId {
        let slot = kernel::inspect(|sched| sched.current().slot());
        id_of(slot).expect("slots are small")
    }

    fn next_thread(&self, previous: Option<ThreadId>) -> Option<ThreadId> {
        let first = previous.map_or(0, |id| slot_of(id) + 1);
        id_of(kernel::inspect(|sched| sched.next_live(first))?)
    }

    fn context(&self, thread: ThreadId) -> Option<Context> {
        kernel::saved_context(slot_of(thread))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_memory_is_accessible() {
        assert!(is_memory(0x8000_0000, 0x180_0000));
        assert!(is_memory(0xc17f_fffc, 4));
        assert!(!is_memory(0x817f_fffd, 4));
        assert!(!is_memory(0xcc00_3000, 4));
        assert!(!is_memory(0xe000_0000, 4));
        assert_eq!(is_memory(0x9000_0000, 4), cfg!(feature = "wii"));
        assert!(!is_memory(0x9400_0000, 4));
    }

    #[test]
    fn registers_can_be_read() {
        assert!(is_hardware(0xcc00_3000, 4));
        assert!(!is_hardware(0xcc00_8000, 4));
        assert!(!is_hardware(0xcc00_7ffe, 4));
        assert_eq!(is_hardware(0xcd00_6800, 4), cfg!(feature = "wii"));
        assert!(!is_hardware(0x8000_0000, 4));
    }

    #[test]
    fn threads_have_numbers_from_one() {
        let main = Program.next_thread(None).unwrap();
        assert_eq!(main.0.get(), 1);
        let idle = Program.next_thread(Some(main)).unwrap();
        assert_eq!(idle.0.get(), 2);
        assert!(Program.context(main).is_some());
        let unknown = id_of(500).unwrap();
        assert!(Program.context(unknown).is_none());
    }
}

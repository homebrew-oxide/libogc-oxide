// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Bluetooth controller in the Wii.

use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::time::Duration;

use ogc::hw::interrupt::{self, IrqCell};
use ogc::ipc;
use ogc::sync::WaitQueue;
use ogc::usb::{Device, INTERNAL_CONTROLLER, Setup};

use crate::transport::{
    COMMAND_REQUEST_TYPE, DATA_BUFFER_SIZE, ENDPOINT_DATA_IN, ENDPOINT_DATA_OUT, ENDPOINT_EVENT,
    EVENT_BUFFER_SIZE, PRODUCT, VENDOR,
};
use crate::{Error, Transport};

/// Failures in a row after which an endpoint counts as dead.
const MAX_FAILURES: u32 = 8;

/// Packet from the controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    /// For [`Stack::handle_event`](crate::Stack::handle_event).
    Event(Vec<u8>),
    /// For [`Stack::handle_acl`](crate::Stack::handle_acl).
    Data(Vec<u8>),
}

struct Shared {
    device: Device,
    packets: IrqCell<VecDeque<Packet>>,
    arrived: WaitQueue,
}

/// Open controller, which takes the packets of the [`Stack`](crate::Stack). It
/// closes once this and every [`Receiver`] is gone.
pub struct Controller(Arc<Shared>);

impl Controller {
    /// Opens the controller and starts to receive. Needs [`ogc::usb::init`].
    #[doc(alias = "physbusif_init")]
    pub fn open() -> ipc::Result<Controller> {
        let shared = Arc::new(Shared {
            device: Device::open(INTERNAL_CONTROLLER, VENDOR, PRODUCT)?,
            packets: IrqCell::new(VecDeque::new()),
            arrived: WaitQueue::new(),
        });
        receive(&shared, Endpoint::Event, 0);
        receive(&shared, Endpoint::Data, 0);
        Ok(Controller(shared))
    }

    /// The side where packets from the controller arrive.
    pub fn receiver(&self) -> Receiver {
        Receiver(self.0.clone())
    }
}

impl Transport for Controller {
    fn send_command(&mut self, command: &[u8]) -> Result<(), Error> {
        let setup = Setup {
            request_type: COMMAND_REQUEST_TYPE,
            ..Setup::default()
        };
        // A lost command shows up as a missing answer.
        self.0
            .device
            .control(setup, ipc::buffer_of(command))
            .then(|_| {});
        Ok(())
    }

    #[doc(alias = "physbusif_output")]
    fn send_data(&mut self, packet: &[u8]) -> Result<(), Error> {
        self.0
            .device
            .bulk(ENDPOINT_DATA_OUT, ipc::buffer_of(packet))
            .then(|_| {});
        Ok(())
    }
}

/// Takes packets from a [`Controller`].
pub struct Receiver(Arc<Shared>);

impl Receiver {
    /// Next packet, if there is one.
    pub fn try_receive(&self) -> Option<Packet> {
        self.0.packets.with(VecDeque::pop_front)
    }

    /// Waits up to `timeout` for a packet.
    pub fn receive(&self, timeout: Duration) -> Option<Packet> {
        // Keeps a packet from arriving between the check and the sleep.
        let _guard = interrupt::disable();
        self.try_receive().or_else(|| {
            self.0.arrived.wait_timeout(timeout);
            self.try_receive()
        })
    }
}

#[derive(Clone, Copy)]
enum Endpoint {
    Event,
    Data,
}

/// Asks for the next packet. The answer asks for the one after it, as long as
/// somebody holds the controller.
fn receive(shared: &Arc<Shared>, endpoint: Endpoint, failures: u32) {
    let request = match endpoint {
        Endpoint::Event => {
            let buffer = ipc::buffer(EVENT_BUFFER_SIZE & !31);
            shared.device.interrupt(ENDPOINT_EVENT, buffer)
        }
        Endpoint::Data => {
            let buffer = ipc::buffer(DATA_BUFFER_SIZE & !31);
            shared.device.bulk(ENDPOINT_DATA_IN, buffer)
        }
    };
    let weak: Weak<Shared> = Arc::downgrade(shared);
    request.then(move |answer| {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        let failures = match answer {
            Ok((len, buffer)) => {
                let data = buffer[..len.min(buffer.len())].to_vec();
                let packet = match endpoint {
                    Endpoint::Event => Packet::Event(data),
                    Endpoint::Data => Packet::Data(data),
                };
                shared.packets.with(|packets| packets.push_back(packet));
                shared.arrived.signal();
                0
            }
            Err(_) => failures + 1,
        };
        if failures < MAX_FAILURES {
            receive(&shared, endpoint, failures);
        }
    });
}

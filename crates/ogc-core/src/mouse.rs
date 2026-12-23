// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2009 Daryl Borth (Tantric)

//! Reports of USB mice.

/// Longest report that is supported.
pub const MAX_REPORT: usize = 32;

/// Movement and buttons since the event before.
#[doc(alias = "mouse_event")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    /// Pressed buttons, with the left one in bit 0, the right one in bit 1 and the
    /// middle one in bit 2.
    pub buttons: u8,
    /// Movement to the right.
    pub x: i8,
    /// Movement down.
    pub y: i8,
    /// Movement of the wheel up.
    pub wheel: i8,
}

/// Decodes the reports of one mouse.
#[derive(Clone, Copy, Debug)]
pub struct Decoder {
    has_wheel: bool,
}

impl Default for Decoder {
    fn default() -> Self {
        Self { has_wheel: true }
    }
}

impl Decoder {
    /// Decodes a report. Returns `None` when it is too short.
    ///
    /// The fourth byte is not part of the standard. It is taken for a wheel until it
    /// is missing or moves by more than one step.
    pub fn decode(&mut self, report: &[u8]) -> Option<Event> {
        let [buttons, x, y, ref rest @ ..] = *report else {
            return None;
        };
        let wheel = rest.first().map(|wheel| *wheel as i8);
        let wheel = wheel.filter(|wheel| self.has_wheel && (-1..=1).contains(wheel));
        self.has_wheel = wheel.is_some();
        Some(Event {
            buttons,
            x: x as i8,
            y: y as i8,
            wheel: wheel.unwrap_or(0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheels_are_recognized() {
        let mut decoder = Decoder::default();
        let event = |buttons, x, y, wheel| {
            Some(Event {
                buttons,
                x,
                y,
                wheel,
            })
        };
        assert_eq!(decoder.decode(&[1, 0xff, 5, 1, 9]), event(1, -1, 5, 1));
        assert_eq!(decoder.decode(&[2, 0, 0, 0xff]), event(2, 0, 0, -1));
        assert_eq!(decoder.decode(&[0, 0]), None);
        assert_eq!(decoder.decode(&[0, 1, 2, 2]), event(0, 1, 2, 0));
        assert_eq!(decoder.decode(&[0, 1, 2, 1]), event(0, 1, 2, 0));

        let mut decoder = Decoder::default();
        assert_eq!(decoder.decode(&[0, 1, 2]), event(0, 1, 2, 0));
        assert_eq!(decoder.decode(&[0, 1, 2, 1]), event(0, 1, 2, 0));
    }
}

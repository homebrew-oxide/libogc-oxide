// SPDX-License-Identifier: BSD-2-Clause
// SPDX-FileCopyrightText: Copyright (c) 1997 The NetBSD Foundation, Inc.

use core::fmt::{self, Display};

use bitflags::bitflags;
use ogc_core::sysconf::Language;

use crate::Symbol;
use crate::maps::{Entry, MAPS, Map};

/// Main part of a [`Layout`], named after a country or language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum Encoding {
    /// Without a key map.
    #[doc(alias = "KB_USER")]
    User = 0x0100,
    #[doc(alias = "KB_US")]
    Us = 0x0200,
    #[doc(alias = "KB_DE")]
    De = 0x0300,
    #[doc(alias = "KB_DK")]
    Dk = 0x0400,
    #[doc(alias = "KB_IT")]
    It = 0x0500,
    #[doc(alias = "KB_FR")]
    Fr = 0x0600,
    #[doc(alias = "KB_UK")]
    Uk = 0x0700,
    #[doc(alias = "KB_JP")]
    Jp = 0x0800,
    #[doc(alias = "KB_SV")]
    Sv = 0x0900,
    #[doc(alias = "KB_NO")]
    No = 0x0a00,
    #[doc(alias = "KB_ES")]
    Es = 0x0b00,
    #[doc(alias = "KB_HU")]
    Hu = 0x0c00,
    #[doc(alias = "KB_BE")]
    Be = 0x0d00,
    #[doc(alias = "KB_RU")]
    Ru = 0x0e00,
    /// Swiss German.
    #[doc(alias = "KB_SG")]
    Sg = 0x0f00,
    /// Swiss French.
    #[doc(alias = "KB_SF")]
    Sf = 0x1000,
    #[doc(alias = "KB_PT")]
    Pt = 0x1100,
    #[doc(alias = "KB_UA")]
    Ua = 0x1200,
    #[doc(alias = "KB_LT")]
    Lt = 0x1300,
    /// Latin American.
    #[doc(alias = "KB_LA")]
    La = 0x1400,
    #[doc(alias = "KB_BR")]
    Br = 0x1500,
    #[doc(alias = "KB_NL")]
    Nl = 0x1600,
    #[doc(alias = "KB_TR")]
    Tr = 0x1700,
    #[doc(alias = "KB_PL")]
    Pl = 0x1800,
    #[doc(alias = "KB_SI")]
    Si = 0x1900,
    /// Canadian French.
    #[doc(alias = "KB_CF")]
    Cf = 0x1a00,
    #[doc(alias = "KB_LV")]
    Lv = 0x1b00,
}

impl Encoding {
    /// Two letters, or `user`.
    #[doc(alias = "KB_ENCTAB")]
    pub fn name(self) -> &'static str {
        match self {
            Encoding::User => "user",
            Encoding::Us => "us",
            Encoding::De => "de",
            Encoding::Dk => "dk",
            Encoding::It => "it",
            Encoding::Fr => "fr",
            Encoding::Uk => "uk",
            Encoding::Jp => "jp",
            Encoding::Sv => "sv",
            Encoding::No => "no",
            Encoding::Es => "es",
            Encoding::Hu => "hu",
            Encoding::Be => "be",
            Encoding::Ru => "ru",
            Encoding::Sg => "sg",
            Encoding::Sf => "sf",
            Encoding::Pt => "pt",
            Encoding::Ua => "ua",
            Encoding::Lt => "lt",
            Encoding::La => "la",
            Encoding::Br => "br",
            Encoding::Nl => "nl",
            Encoding::Tr => "tr",
            Encoding::Pl => "pl",
            Encoding::Si => "si",
            Encoding::Cf => "cf",
            Encoding::Lv => "lv",
        }
    }
}

bitflags! {
    /// Changes to a [`Layout`]. Except for [`Variant::META_ESCAPE`], only the combinations in [`Layout::all`] have a
    /// key map.
    #[doc(alias = "KB_VARTAB")]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Variant: u32 {
        /// Accents are characters of their own.
        #[doc(alias = "KB_NODEAD")]
        const NO_DEAD_KEYS = 0x00_0001;
        #[doc(alias = "KB_DECLK")]
        const DEC_LK = 0x00_0002;
        #[doc(alias = "KB_LK401")]
        const LK401 = 0x00_0004;
        /// The left control key and caps lock change places.
        #[doc(alias = "KB_SWAPCTRLCAPS")]
        const SWAP_CONTROL_CAPS = 0x00_0008;
        #[doc(alias = "KB_DVORAK")]
        const DVORAK = 0x00_0010;
        /// The program sends an escape character before those typed with alt.
        #[doc(alias("KB_METAESC", "KB_HANDLEDBYWSKBD"))]
        const META_ESCAPE = 0x00_0020;
        /// F1 to F12 are escape and F1 to F11.
        #[doc(alias = "KB_IOPENER")]
        const IOPENER = 0x00_0040;
        #[doc(alias = "KB_MACHDEP")]
        const MACHINE_DEPENDENT = 0x00_0080;
        #[doc(alias = "KB_APPLE")]
        const APPLE = 0x01_0000;
    }
}

/// Arrangement of the keys.
///
/// Its name is the one of the encoding, followed by those of the variants, for
/// example `us` or `fr-swapctrlcaps-dvorak`.
#[doc(alias("kbd_t", "KB_ENCODING", "KB_VARIANT"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layout {
    pub encoding: Encoding,
    pub variant: Variant,
}

impl Layout {
    pub const fn new(encoding: Encoding) -> Layout {
        Layout {
            encoding,
            variant: Variant::empty(),
        }
    }

    /// All layouts with a key map.
    pub fn all() -> impl Iterator<Item = Layout> {
        MAPS.iter().map(|map| map.layout)
    }

    /// Finds a layout by its name.
    #[doc(alias = "_get_keymap_by_name")]
    pub fn from_name(name: &str) -> Option<Layout> {
        Layout::all().find(|layout| layout.names().eq(name.split('-')))
    }

    /// Finds the layout that the file `/wiikbd.map` names. The name ends at the
    /// first byte that is neither a letter nor a hyphen.
    pub fn from_file(data: &[u8]) -> Option<Layout> {
        if data.len() >= 64 {
            return None;
        }
        let is_name = |byte: &u8| *byte == b'-' || byte.is_ascii_alphabetic();
        let len = data.iter().take_while(|byte| is_name(byte)).count();
        Layout::from_name(core::str::from_utf8(&data[..len]).ok()?)
    }

    /// Usual layout for the language of the system menu.
    pub fn for_language(language: Language) -> Layout {
        Layout::new(match language {
            Language::German => Encoding::De,
            Language::Japanese => Encoding::Jp,
            Language::French => Encoding::Fr,
            Language::Spanish => Encoding::Es,
            Language::Italian => Encoding::It,
            Language::Dutch => Encoding::Nl,
            _ => Encoding::Us,
        })
    }

    fn names(self) -> impl Iterator<Item = &'static str> {
        let variants = [
            (Variant::NO_DEAD_KEYS, "nodead"),
            (Variant::DEC_LK, "declk"),
            (Variant::LK401, "lk401"),
            (Variant::SWAP_CONTROL_CAPS, "swapctrlcaps"),
            (Variant::DVORAK, "dvorak"),
            (Variant::META_ESCAPE, "metaesc"),
            (Variant::IOPENER, "iopener"),
            (Variant::MACHINE_DEPENDENT, "machdep"),
            (Variant::APPLE, "apple"),
        ];
        let set = variants.into_iter();
        let set = set.filter(move |&(variant, _)| self.variant.contains(variant));
        core::iter::once(self.encoding.name()).chain(set.map(|(_, name)| name))
    }

    /// Looks up a key by its USB code. A key that the layout does not know has
    /// no symbols, and a layout without a key map knows none.
    #[doc(alias = "wskbd_get_mapentry")]
    pub fn key(self, code: u8) -> KeySymbols {
        let mut layout = Some(Layout {
            variant: self.variant - Variant::META_ESCAPE,
            ..self
        });
        while let Some(map) = layout.and_then(Map::find) {
            if let Some(entry) = map.entries.iter().find(|entry| entry.key == code) {
                return KeySymbols::new(entry);
            }
            layout = map.base;
        }
        KeySymbols::NONE
    }
}

impl Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, name) in self.names().enumerate() {
            if i > 0 {
                f.write_str("-")?;
            }
            f.write_str(name)?;
        }
        Ok(())
    }
}

impl Map {
    fn find(layout: Layout) -> Option<&'static Map> {
        MAPS.iter().find(|map| map.layout == layout)
    }
}

/// What a key means.
#[doc(alias = "wscons_keymap")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeySymbols {
    /// Command of a text console, which [`Keyboard`](crate::Keyboard) ignores.
    pub command: Symbol,
    /// Normal and with shift.
    #[doc(alias = "group1")]
    pub normal: [Symbol; 2],
    /// With AltGr, and with shift and AltGr.
    #[doc(alias = "group2")]
    pub alternate: [Symbol; 2],
}

impl KeySymbols {
    const NONE: KeySymbols = KeySymbols {
        command: Symbol::VOIDSYMBOL,
        normal: [Symbol::VOIDSYMBOL; 2],
        alternate: [Symbol::VOIDSYMBOL; 2],
    };

    #[doc(alias = "fillmapentry")]
    fn new(entry: &Entry) -> KeySymbols {
        let shifted = |symbol: Symbol| [symbol, symbol.to_uppercase()];
        let (normal, alternate) = match *entry.symbols {
            [a] => (shifted(a), shifted(a)),
            [a, b] => ([a, b], [a, b]),
            [a, b, c] => ([a, b], shifted(c)),
            [a, b, c, d] => ([a, b], [c, d]),
            _ => (KeySymbols::NONE.normal, KeySymbols::NONE.alternate),
        };
        KeySymbols {
            command: entry.command,
            normal,
            alternate,
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use super::*;

    #[test]
    fn layouts_have_names() {
        for layout in Layout::all() {
            assert_eq!(Layout::from_name(&layout.to_string()), Some(layout));
        }
        let bepo = Layout {
            encoding: Encoding::Fr,
            variant: Variant::DVORAK | Variant::SWAP_CONTROL_CAPS,
        };
        assert_eq!(bepo.to_string(), "fr-swapctrlcaps-dvorak");
        assert_eq!(Layout::from_name("user"), None);
        assert_eq!(Layout::from_name(""), None);
        assert_eq!(
            Layout::from_file(b"de-nodead\r\n"),
            Layout::from_name("de-nodead")
        );
        assert_eq!(Layout::from_file(b"pl"), Some(Layout::new(Encoding::Pl)));
        assert_eq!(Layout::from_file(&[0xff; 4]), None);
        assert_eq!(Layout::from_file(&[b' '; 64]), None);
    }

    #[test]
    fn keys_come_from_the_base_as_well() {
        let swiss = Layout::from_name("sf-nodead").unwrap();
        assert_eq!(swiss.key(4).normal, [Symbol::SMALL_A, Symbol::CAPITAL_A]);
        assert_eq!(swiss.key(28).normal[0], Symbol::SMALL_Z);
        let us = Layout::new(Encoding::Us);
        assert_eq!(us.key(58).command, Symbol::CMD_SCREEN0);
        assert_eq!(us.key(58).normal, [Symbol::F1, Symbol::SHIFTED_F1]);
        assert_eq!(us.key(3), KeySymbols::NONE);
        assert_eq!(Layout::new(Encoding::User).key(4), KeySymbols::NONE);
    }

    #[test]
    fn maps_are_sound() {
        for map in MAPS {
            assert!(map.entries.iter().all(|entry| entry.symbols.len() <= 4));
            assert!(map.base.is_none_or(|base| Map::find(base).is_some()));
            assert!(
                (0..=255)
                    .all(|code| map.layout.key(code).command.group() != crate::Group::Character)
            );
        }
    }
}

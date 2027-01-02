//! Baked light as bytes, for the files it is kept in: numbers low byte first, a count before what
//! there are several of. What cannot be read is `None`, never a panic.

use super::doors::{Open, Solved};
use super::layers::{Circuit, Key, Layer};
use super::page::{self, Texel};
use glam::Vec3;
use modkit_core::world_extension::{ModelAmbient, VerticalLight};
use std::sync::Arc;

pub(super) trait Packed: Sized {
    fn pack(&self, to: &mut Vec<u8>);
    /// Takes one off the front of `from`.
    fn unpack(from: &mut &[u8]) -> Option<Self>;
}

/// Everything in `from`, which has nothing after it.
pub(super) fn whole<T: Packed>(mut from: &[u8]) -> Option<T> {
    let value = T::unpack(&mut from)?;
    from.is_empty().then_some(value)
}

macro_rules! numbers {
    ($($number:ty),*) => {$(
        impl Packed for $number {
            fn pack(&self, to: &mut Vec<u8>) {
                to.extend_from_slice(&self.to_le_bytes());
            }
            fn unpack(from: &mut &[u8]) -> Option<Self> {
                let (own, rest) = from.split_first_chunk()?;
                *from = rest;
                Some(Self::from_le_bytes(*own))
            }
        }
    )*};
}
numbers!(u8, u16, u32, u64, f32);

/// Packs a struct as its fields, one after the other.
macro_rules! fields {
    ($name:ident { $($field:ident),* $(; ..$rest:expr)? }) => {
        impl Packed for $name {
            fn pack(&self, to: &mut Vec<u8>) {
                $(self.$field.pack(to);)*
            }
            fn unpack(from: &mut &[u8]) -> Option<Self> {
                Some(Self { $($field: Packed::unpack(from)?,)* $(..$rest)? })
            }
        }
    };
}
pub(super) use fields;
fields!(Key { of, open });
fields!(Layer { style, light });
fields!(Circuit {
    style,
    direct,
    light
});
fields!(VerticalLight { base, step, levels });
fields!(ModelAmbient {
    cube,
    profile,
    suppress_self_illum,
    styles,
    levels;
    // Given to the doors once their light is made.
    ..Default::default()
});

impl Packed for usize {
    fn pack(&self, to: &mut Vec<u8>) {
        (*self as u64).pack(to);
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        u64::unpack(from)?.try_into().ok()
    }
}

impl Packed for bool {
    fn pack(&self, to: &mut Vec<u8>) {
        u8::from(*self).pack(to);
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        Some(u8::unpack(from)? != 0)
    }
}

impl Packed for Vec3 {
    fn pack(&self, to: &mut Vec<u8>) {
        self.to_array().pack(to);
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        <[f32; 3]>::unpack(from).map(Self::from)
    }
}

impl Packed for String {
    fn pack(&self, to: &mut Vec<u8>) {
        self.len().pack(to);
        to.extend_from_slice(self.as_bytes());
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        let length = usize::unpack(from)?;
        let (own, rest) = from.split_at_checked(length)?;
        *from = rest;
        Self::from_utf8(own.to_vec()).ok()
    }
}

impl<T: Packed> Packed for Arc<T> {
    fn pack(&self, to: &mut Vec<u8>) {
        (**self).pack(to);
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        T::unpack(from).map(Self::new)
    }
}

impl<T: Packed> Packed for Option<T> {
    fn pack(&self, to: &mut Vec<u8>) {
        self.is_some().pack(to);
        self.iter().for_each(|own| own.pack(to));
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        match bool::unpack(from)? {
            true => T::unpack(from).map(Some),
            false => Some(None),
        }
    }
}

impl<T: Packed, const N: usize> Packed for [T; N] {
    fn pack(&self, to: &mut Vec<u8>) {
        self.iter().for_each(|own| own.pack(to));
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        let own = [(); N].map(|()| T::unpack(from));
        own.iter().all(Option::is_some).then(|| {
            // Checked just now.
            own.map(|own| own.expect("there"))
        })
    }
}

impl<T: Packed> Packed for Vec<T> {
    fn pack(&self, to: &mut Vec<u8>) {
        self.len().pack(to);
        self.iter().for_each(|own| own.pack(to));
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        // A count from a damaged file takes no room: what it counts is not there.
        let count = usize::unpack(from)?;
        (0..count).map(|_| T::unpack(from)).collect()
    }
}

impl<A: Packed, B: Packed> Packed for (A, B) {
    fn pack(&self, to: &mut Vec<u8>) {
        self.0.pack(to);
        self.1.pack(to);
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        Some((A::unpack(from)?, B::unpack(from)?))
    }
}

impl Packed for Open {
    fn pack(&self, to: &mut Vec<u8>) {
        self.0.pack(to);
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        Packed::unpack(from).map(Self)
    }
}

/// Texels as the half floats their page holds, which lose nothing on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Texels(pub(super) Vec<Texel>);

impl Packed for Texels {
    fn pack(&self, to: &mut Vec<u8>) {
        self.0.len().pack(to);
        let values = self.0.iter().flatten().flat_map(|light| light.to_array());
        values.for_each(|value| page::half(value).pack(to));
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        let count = usize::unpack(from)?;
        let light = |from: &mut &[u8]| {
            let own = <[[u16; 3]; 4]>::unpack(from)?;
            Some(own.map(|light| Vec3::from(light.map(page::whole))))
        };
        (0..count)
            .map(|_| light(from))
            .collect::<Option<_>>()
            .map(Self)
    }
}

/// Values of which most are nothing: how many of these, how many others, and the others, by turns.
struct Sparse<T>(T);

impl Sparse<&[Vec3]> {
    fn pack(&self, to: &mut Vec<u8>) {
        self.0.len().pack(to);
        let mut rest = self.0;
        while !rest.is_empty() {
            let none = rest.iter().take_while(|v| **v == Vec3::ZERO).count();
            rest = &rest[none..];
            let some = rest.iter().take_while(|v| **v != Vec3::ZERO).count();
            (none as u32, some as u32).pack(to);
            rest[..some].iter().for_each(|v| v.pack(to));
            rest = &rest[some..];
        }
    }
}

impl Sparse<Vec<Vec3>> {
    fn unpack(from: &mut &[u8]) -> Option<Vec<Vec3>> {
        /// More texels than any file makes: a damaged count would take all memory.
        const MOST: usize = 1 << 26;
        let count = usize::unpack(from).filter(|n| *n <= MOST)?;
        let mut all = Vec::new();
        while all.len() < count {
            let (none, some) = <(u32, u32)>::unpack(from)?;
            let next = all.len() + none as usize;
            if none == 0 && some == 0 || next + some as usize > count {
                return None;
            }
            all.resize(next, Vec3::ZERO);
            for _ in 0..some {
                all.push(Vec3::unpack(from)?);
            }
        }
        Some(all)
    }
}

impl Packed for Solved {
    fn pack(&self, to: &mut Vec<u8>) {
        Sparse(&self.shut[..]).pack(to);
        self.open.len().pack(to);
        for (open, light) in &self.open {
            open.pack(to);
            Sparse(&light[..]).pack(to);
        }
        self.faint.pack(to);
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        let shut = Sparse::<Vec<Vec3>>::unpack(from)?;
        let count = usize::unpack(from)?;
        let open = (0..count).map(|_| {
            let open = Open::unpack(from)?;
            Some((open, Sparse::<Vec<Vec3>>::unpack(from)?))
        });
        Some(Self {
            shut,
            open: open.collect::<Option<_>>()?,
            faint: Packed::unpack(from)?,
        })
    }
}

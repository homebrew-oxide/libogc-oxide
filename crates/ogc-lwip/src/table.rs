// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

use alloc::vec::Vec;

/// Entries in the order of their creation. An id is never used twice.
#[derive(Debug)]
pub(crate) struct Table<T> {
    entries: Vec<(u32, T)>,
    next_id: u32,
    capacity: usize,
}

impl<T> Table<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: Vec::new(),
            next_id: 0,
            capacity,
        }
    }

    pub fn insert(&mut self, value: T) -> Option<u32> {
        if self.is_full() {
            return None;
        }
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        self.entries.push((id, value));
        Some(id)
    }

    pub fn get(&self, id: u32) -> Option<&T> {
        self.iter()
            .find_map(|(i, value)| (i == id).then_some(value))
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut T> {
        self.iter_mut()
            .find_map(|(i, value)| (i == id).then_some(value))
    }

    pub fn remove(&mut self, id: u32) -> Option<T> {
        let index = self.entries.iter().position(|(i, _)| *i == id)?;
        Some(self.entries.remove(index).1)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (u32, &T)> {
        self.entries.iter().map(|(id, value)| (*id, value))
    }

    pub fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = (u32, &mut T)> {
        self.entries.iter_mut().map(|(id, value)| (*id, value))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn is_full(&self) -> bool {
        self.entries.len() >= self.capacity
    }
}

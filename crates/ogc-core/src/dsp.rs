// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Tasks that take turns on the signal processor.
//!
//! The boot program of the processor and the program of each task follow a fixed
//! exchange of mails. [`Tasks`] decides which mails to send.

use alloc::vec::Vec;

/// First mail of the boot program.
pub const READY: u32 = 0x8071_feed;

const TASK_STARTED: u32 = 0xdcd1_0000;
const TASK_RESUMED: u32 = 0xdcd1_0001;
const TASK_YIELDS: u32 = 0xdcd1_0002;
const TASK_FINISHED: u32 = 0xdcd1_0003;
const TASK_REQUEST: u32 = 0xdcd1_0004;

const SWITCH: u32 = 0xcdd1_0001;
const STOP: u32 = 0xcdd1_0002;
const CONTINUE: u32 = 0xcdd1_0003;

/// Copy of a part of the processor's memory in main memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// Physical address in main memory.
    pub memory: u32,
    /// Size in bytes.
    pub len: u32,
    /// Address in the memory of the processor.
    pub target: u16,
}

/// What the processor needs to know about a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task {
    /// Tasks with a low number are more important.
    pub priority: u32,
    /// Instructions.
    pub code: Image,
    /// Data, which is saved here while other tasks run.
    pub data: Image,
    /// Address of the first instruction.
    pub start: u16,
    /// Address where the task goes on after other tasks ran.
    pub resume: u16,
}

/// What a task is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Waits to be started.
    #[doc(alias = "DSPTASK_INIT")]
    Waiting,
    #[doc(alias = "DSPTASK_RUN")]
    Running,
    /// Made room for another task.
    #[doc(alias = "DSPTASK_YIELD")]
    Paused,
    #[doc(alias = "DSPTASK_DONE")]
    Finished,
}

/// Something that happened to a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Started,
    /// Runs again after it offered to make room.
    Resumed,
    /// The program asks for something.
    Request,
    Finished,
}

/// Answer to a mail.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Report this before sending the mails.
    pub before: Option<(u32, Event)>,
    pub mails: Vec<u32>,
    /// Report this after sending the mails.
    pub after: Option<(u32, Event)>,
}

#[derive(Debug)]
struct Entry {
    id: u32,
    task: Task,
    state: State,
    is_canceled: bool,
}

/// List of tasks, the most important first.
#[derive(Debug, Default)]
pub struct Tasks {
    entries: Vec<Entry>,
    last_id: u32,
    current: Option<u32>,
    /// Task that runs next, regardless of the order.
    urgent: Option<u32>,
}

impl Tasks {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            last_id: 0,
            current: None,
            urgent: None,
        }
    }

    fn position(&self, id: u32) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    /// Adds a task and names it. When it is the only one, the boot program has to
    /// receive the returned mails.
    #[doc(alias = "__dsp_inserttask")]
    #[doc(alias = "__dsp_boottask")]
    pub fn add(&mut self, task: Task) -> (u32, Option<[u32; 10]>) {
        self.last_id = self.last_id.wrapping_add(1);
        let id = self.last_id;
        let at = self
            .entries
            .partition_point(|e| e.task.priority <= task.priority);
        self.entries.insert(
            at,
            Entry {
                id,
                task,
                state: State::Waiting,
                is_canceled: false,
            },
        );
        let is_only = self.entries.len() == 1;
        let boot = is_only.then(|| {
            self.current = Some(id);
            [
                0x80f3_a001,
                task.code.memory,
                0x80f3_c002,
                task.code.target.into(),
                0x80f3_a002,
                task.code.len,
                0x80f3_b002,
                0,
                0x80f3_d001,
                task.start.into(),
            ]
        });
        (id, boot)
    }

    /// State of a task. Tasks that left the list are finished.
    pub fn state(&self, id: u32) -> State {
        self.position(id)
            .map_or(State::Finished, |at| self.entries[at].state)
    }

    /// Ends the task the next time it offers to make room.
    pub fn cancel(&mut self, id: u32) {
        if let Some(at) = self.position(id) {
            self.entries[at].is_canceled = true;
        }
    }

    /// Makes this the next task, if it is running or more important than the one
    /// that is. The second value tells whether to interrupt the processor.
    pub fn prefer(&mut self, id: u32) -> (bool, bool) {
        let (Some(at), Some(current)) = (
            self.position(id),
            self.current.and_then(|c| self.position(c)),
        ) else {
            return (false, false);
        };
        let running = &self.entries[current];
        if at == current {
            self.urgent = Some(id);
            return (true, false);
        }
        if self.entries[at].task.priority >= running.task.priority {
            return (false, false);
        }
        self.urgent = Some(id);
        (true, running.state == State::Running)
    }

    /// Reacts to a mail of the running task.
    #[doc(alias = "__dsp_def_taskcb")]
    pub fn handle(&mut self, mail: u32) -> Step {
        let Some(at) = self.current.and_then(|c| self.position(c)) else {
            return Step::default();
        };
        let id = self.entries[at].id;
        let report = |event| Step {
            after: Some((id, event)),
            ..Step::default()
        };
        match mail {
            TASK_STARTED | TASK_RESUMED => {
                self.entries[at].state = State::Running;
                report(if mail == TASK_STARTED {
                    Event::Started
                } else {
                    Event::Resumed
                })
            }
            TASK_REQUEST => report(Event::Request),
            TASK_YIELDS if !self.entries[at].is_canceled => {
                let next = self.next(at);
                if next == at {
                    return Step {
                        mails: Vec::from([CONTINUE]),
                        ..report(Event::Resumed)
                    };
                }
                let mails = self.switch(Some(self.entries[at].task.data), next);
                self.entries[at].state = State::Paused;
                self.current = Some(self.entries[next].id);
                Step {
                    mails,
                    ..Step::default()
                }
            }
            TASK_YIELDS | TASK_FINISHED => {
                self.urgent = self.urgent.filter(|&urgent| urgent != id);
                let next = self.next(at);
                let (mails, current) = if next == at {
                    (Vec::from([STOP]), None)
                } else {
                    (self.switch(None, next), Some(self.entries[next].id))
                };
                self.entries.remove(at);
                self.current = current;
                Step {
                    before: Some((id, Event::Finished)),
                    mails,
                    after: None,
                }
            }
            _ => Step::default(),
        }
    }

    /// Picks the task after the one at `at`.
    fn next(&mut self, at: usize) -> usize {
        self.urgent
            .take()
            .and_then(|id| self.position(id))
            .unwrap_or((at + 1) % self.entries.len())
    }

    /// Mails that save the data of one task and load another.
    #[doc(alias = "__dsp_exectask")]
    fn switch(&self, save: Option<Image>, load: usize) -> Vec<u32> {
        let image = |i: Image| [i.memory, i.len, i.target.into()];
        let Entry { task, state, .. } = &self.entries[load];
        let mut mails = Vec::from([SWITCH]);
        mails.extend(image(save.unwrap_or_default()));
        mails.extend(image(task.code));
        if *state == State::Waiting {
            mails.extend([task.start.into(), 0, 0, 0]);
        } else {
            mails.push(task.resume.into());
            mails.extend(image(task.data));
        }
        mails
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(priority: u32) -> Task {
        let image = |n| Image {
            memory: priority * 0x100 + n,
            len: 0x20,
            target: n as u16,
        };
        Task {
            priority,
            code: image(1),
            data: image(2),
            start: 0x10,
            resume: 0x30,
        }
    }

    #[test]
    fn first_task_is_booted() {
        let mut tasks = Tasks::new();
        let (id, boot) = tasks.add(task(5));
        assert_eq!(
            boot.unwrap(),
            [
                0x80f3_a001,
                0x501,
                0x80f3_c002,
                1,
                0x80f3_a002,
                0x20,
                0x80f3_b002,
                0,
                0x80f3_d001,
                0x10
            ]
        );
        assert_eq!(tasks.state(id), State::Waiting);
        assert_eq!(tasks.handle(TASK_STARTED).after, Some((id, Event::Started)));
        assert_eq!(tasks.state(id), State::Running);
        assert_eq!(tasks.handle(TASK_REQUEST).after, Some((id, Event::Request)));
        let step = tasks.handle(TASK_YIELDS);
        assert_eq!(step.mails, [CONTINUE]);
        assert_eq!(step.after, Some((id, Event::Resumed)));
        let step = tasks.handle(TASK_FINISHED);
        assert_eq!(step.before, Some((id, Event::Finished)));
        assert_eq!(step.mails, [STOP]);
        assert_eq!(tasks.state(id), State::Finished);
        assert_eq!(tasks.handle(TASK_REQUEST), Step::default());
        assert!(tasks.add(task(1)).1.is_some());
    }

    #[test]
    fn tasks_take_turns() {
        let mut tasks = Tasks::new();
        let (low, _) = tasks.add(task(5));
        tasks.handle(TASK_STARTED);
        let (high, boot) = tasks.add(task(3));
        assert_eq!(boot, None);
        // `low` is the last in the list, so the first follows.
        let step = tasks.handle(TASK_YIELDS);
        assert_eq!(
            step.mails,
            [SWITCH, 0x502, 0x20, 2, 0x301, 0x20, 1, 0x10, 0, 0, 0]
        );
        assert_eq!(tasks.state(low), State::Paused);
        tasks.handle(TASK_STARTED);
        assert_eq!(tasks.state(high), State::Running);
        let step = tasks.handle(TASK_FINISHED);
        assert_eq!(
            step.mails,
            [SWITCH, 0, 0, 0, 0x501, 0x20, 1, 0x30, 0x502, 0x20, 2]
        );
        assert_eq!(
            tasks.handle(TASK_RESUMED).after,
            Some((low, Event::Resumed))
        );
    }

    #[test]
    fn preferred_task_jumps_the_queue() {
        let mut tasks = Tasks::new();
        let (a, _) = tasks.add(task(5));
        let (b, _) = tasks.add(task(3));
        let (c, _) = tasks.add(task(4));
        assert_eq!(tasks.prefer(c), (true, false));
        tasks.handle(TASK_STARTED);
        assert_eq!(tasks.prefer(c), (true, true));
        tasks.handle(TASK_YIELDS);
        assert_eq!(tasks.current, Some(c));
        assert_eq!(tasks.prefer(a), (false, false));
        assert_eq!(tasks.prefer(c), (true, false));
        assert_eq!(tasks.handle(TASK_YIELDS).mails, [CONTINUE]);
        tasks.cancel(c);
        assert_eq!(tasks.handle(TASK_YIELDS).before, Some((c, Event::Finished)));
        assert_eq!(tasks.current, Some(a));
        assert_eq!(tasks.state(b), State::Waiting);
    }

    #[test]
    fn others_continue_after_a_preferred_task() {
        let mut tasks = Tasks::new();
        let (a, _) = tasks.add(task(5));
        let (b, _) = tasks.add(task(3));
        tasks.handle(TASK_STARTED);
        tasks.prefer(a);
        let step = tasks.handle(TASK_FINISHED);
        assert_eq!(step.before, Some((a, Event::Finished)));
        assert_eq!(step.mails[0], SWITCH);
        assert_eq!(tasks.current, Some(b));
    }
}

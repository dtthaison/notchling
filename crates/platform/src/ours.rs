use crate::waiting::{Born, Socket};
use std::io::{self, ErrorKind};
use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};

pub struct Ours<S: Socket> {
    stream: ManuallyDrop<S>,
    born: Born,
}

impl<S: Socket> Ours<S> {
    pub fn new(stream: S) -> Ours<S> {
        let born = Born::of(&stream);
        Ours {
            stream: ManuallyDrop::new(stream),
            born,
        }
    }

    pub fn lent(&self) -> Ours<&S> {
        Ours {
            stream: ManuallyDrop::new(&*self.stream),
            born: self.born,
        }
    }

    pub fn born(&self) -> Born {
        self.born
    }

    pub fn is_ours(&self) -> bool {
        self.born.is_still(&*self.stream)
    }
}

impl<S: Socket> Deref for Ours<S> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.stream
    }
}

impl<S: Socket> DerefMut for Ours<S> {
    fn deref_mut(&mut self) -> &mut S {
        &mut self.stream
    }
}

impl<S: Socket> Drop for Ours<S> {
    fn drop(&mut self) {
        if std::mem::needs_drop::<S>() && self.is_ours() {
            unsafe { ManuallyDrop::drop(&mut self.stream) }
        }
    }
}

#[cfg(unix)]
pub fn is_lost(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EBADF) | Some(libc::ENOTSOCK)
    )
}

#[cfg(not(unix))]
pub fn is_lost(_: &io::Error) -> bool {
    false
}

const LOST_IN_A_ROW: u32 = 3;

pub struct Listening<L: Socket> {
    listener: Option<Ours<L>>,
    lost: u32,
}

impl<L: Socket> Listening<L> {
    pub fn new(listener: L) -> Listening<L> {
        Listening {
            listener: Some(Ours::new(listener)),
            lost: 0,
        }
    }

    pub fn listener(&self) -> Option<&L> {
        self.listener.as_deref()
    }

    pub fn accept<T>(
        &mut self,
        accept: impl FnOnce(&L) -> io::Result<T>,
        bind: impl FnOnce() -> io::Result<L>,
    ) -> io::Result<T> {
        let listener = match self.listener.take() {
            Some(listener) => listener,
            None => Ours::new(bind()?),
        };
        let got = accept(&listener);
        let lost = got.as_ref().err().is_some_and(|e| {
            is_lost(e) || (e.kind() != ErrorKind::WouldBlock && !listener.is_ours())
        });
        self.lost = if lost { self.lost + 1 } else { 0 };
        if self.lost < LOST_IN_A_ROW {
            self.listener = Some(listener);
        } else {
            self.lost = 0;
        }
        got
    }
}

#[cfg(all(test, unix))]
#[path = "ours_tests.rs"]
mod tests;

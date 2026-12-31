use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;

type Kept = HashMap<TypeId, Box<dyn Any>>;

thread_local! {
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
}

pub struct OpenConnection {
    before: Option<Kept>,
}

pub fn open() -> OpenConnection {
    let before = KEPT.with(|k| k.borrow_mut().replace(Kept::new()));
    OpenConnection { before }
}

impl Drop for OpenConnection {
    fn drop(&mut self) {
        let before = self.before.take();
        let _over = KEPT.with(|k| std::mem::replace(&mut *k.borrow_mut(), before));
    }
}

pub fn kept<T: Clone + 'static>() -> Option<T> {
    KEPT.with(|k| {
        let kept = k.borrow();
        let value = kept.as_ref()?.get(&TypeId::of::<T>())?;
        value.downcast_ref::<T>().cloned()
    })
}

pub fn keep<T: 'static>(value: T) {
    let _old = KEPT.with(|k| {
        let mut kept = k.borrow_mut();
        kept.as_mut()?.insert(TypeId::of::<T>(), Box::new(value))
    });
}

#[cfg(test)]
#[path = "per_connection_tests.rs"]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;

use iced::advanced::image::Id;
use iced::widget::image::Handle;

const DARKENED: f32 = 0.4;

pub(crate) fn darken(pixels: &mut [u8]) {
    for [red, green, blue, _] in pixels.as_chunks_mut::<4>().0 {
        for channel in [red, green, blue] {
            *channel = (f32::from(*channel) * DARKENED) as u8;
        }
    }
}

pub(crate) fn darkened(handle: &Handle) -> Option<Handle> {
    let Handle::Rgba { width, height, pixels, .. } = handle else {
        return None;
    };

    let mut shaded = pixels.to_vec();

    darken(&mut shaded);
    Some(Handle::from_rgba(*width, *height, shaded))
}

#[derive(Default)]
pub(crate) struct Shades {
    held: RefCell<HashMap<Id, Handle>>,
}

impl Shades {
    pub(crate) fn clear(&self) {
        self.held.borrow_mut().clear();
    }

    pub(crate) fn get(&self, handle: &Handle) -> Option<Handle> {
        let id = handle.id();

        if let Some(held) = self.held.borrow().get(&id) {
            return Some(held.clone());
        }

        let shaded = darkened(handle)?;

        self.held.borrow_mut().insert(id, shaded.clone());
        Some(shaded)
    }
}


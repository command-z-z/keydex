//! Serialize the transient modifier, button events and modifier release on
//! a single Wayland connection, without synthesizing application shortcuts.
use super::{Input, Pointer};
use anyhow::{Context, Result};
use rustix::fs::{MemfdFlags, memfd_create};
use std::{
    fs::File,
    io::{Seek, Write},
    os::fd::AsFd,
};
use wayland_client::{
    Connection, delegate_noop,
    protocol::{wl_keyboard::KeymapFormat, wl_seat::WlSeat},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use xkbcommon::xkb;

delegate_noop!(Input: ignore WlSeat);
delegate_noop!(Input: ZwpVirtualKeyboardV1);
delegate_noop!(Input: ZwpVirtualKeyboardManagerV1);

pub(super) struct Modifier {
    keyboard: ZwpVirtualKeyboardV1,
    seat: WlSeat,
    conn: Connection,
}

impl Drop for Modifier {
    fn drop(&mut self) {
        self.keyboard.modifiers(0, 0, 0, 0);
        self.keyboard.destroy();
        self.seat.release();
        let _ = self.conn.flush();
    }
}

impl Pointer {
    pub(super) fn hold_modifier(&mut self, name: &str) -> Result<Modifier> {
        let qh = self.queue.handle();
        let manager: ZwpVirtualKeyboardManagerV1 = self
            .globals
            .bind(&qh, 1..=1, ())
            .context("native modifier clicks require zwp_virtual_keyboard_manager_v1")?;
        let seat: WlSeat = self
            .globals
            .bind(&qh, 5..=5, ())
            .context("no usable keyboard seat")?;
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map = xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            "",
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .context("cannot load the local XKB keymap")?;
        let mask = 1u32
            .checked_shl(map.mod_get_index(name))
            .context("unknown XKB modifier")?;
        let mut text = map.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
        text.push('\0');
        let mut file = File::from(memfd_create("keydex-modifier", MemfdFlags::CLOEXEC)?);
        file.write_all(text.as_bytes())?;
        file.rewind()?;
        let keyboard = manager.create_virtual_keyboard(&seat, &qh, ());
        keyboard.keymap(
            KeymapFormat::XkbV1 as u32,
            file.as_fd(),
            text.len().try_into()?,
        );
        let held = Modifier {
            keyboard,
            seat,
            conn: self.conn.clone(),
        };
        held.keyboard.modifiers(mask, 0, 0, 0);
        self.queue.roundtrip(&mut Input)?;
        Ok(held)
    }
}

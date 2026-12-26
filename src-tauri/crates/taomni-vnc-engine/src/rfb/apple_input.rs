//! Apple Screen Sharing (RFB 003.889) pointer and scroll wire translation.
//!
//! MacOS `screensharingd` switches its pointer semantics when the viewer echoes
//! `RFB 003.889`:
//!
//! - Mouse buttons use Apple's numbering: bit 0 left, bit 1 right, bit 2
//!   middle. Standard RFB numbers bit 1 middle and bit 2 right, so the two
//!   bits swap.
//! - Wheel bits in a plain `0x05` PointerEvent scroll by one pixel per
//!   press/release pair. Screen Sharing's own viewer sends `0x17` kind 11
//!   ScrollWheel messages carrying line and point deltas instead.
//!
//! The renderer and WebSocket relay keep standard RFB masks; `RfbWriter`
//! translates them here only when the session negotiated `003.889`, so
//! TigerVNC, vino, RealVNC and other standard servers are untouched.

/// Standard RFB button bits that carry a wheel notch (bits 3-6).
pub(crate) const WHEEL_MASK: u8 = 0x08 | 0x10 | 0x20 | 0x40;
const WHEEL_UP: u8 = 0x08;
const WHEEL_DOWN: u8 = 0x10;
const WHEEL_LEFT: u8 = 0x20;
const WHEEL_RIGHT: u8 = 0x40;

/// Standard RFB middle (bit 1) and right (bit 2) buttons.
const BUTTON_MIDDLE: u8 = 0x02;
const BUTTON_RIGHT: u8 = 0x04;
const BUTTONS_SWAPPED: u8 = BUTTON_MIDDLE | BUTTON_RIGHT;

/// Points one physical wheel notch scrolls. Screen Sharing.app sends ten
/// points (one line) per notch, and macOS applies its own wheel handling.
pub(crate) const POINTS_PER_NOTCH: i32 = 10;
const POINTS_PER_LINE: i32 = 10;

/// Total size of an Apple `0x17` kind 11 version 1 ScrollWheel message.
pub(crate) const SCROLL_WHEEL_BYTES: usize = 58;
const SCROLL_WHEEL_KIND: u16 = 11;
const SCROLL_WHEEL_REST_LEN: u16 = 54;

/// Translate a standard RFB button mask into Apple's button numbering.
/// Wheel bits are not part of the button state and should be split off with
/// [`split_pointer_mask`] first.
pub(crate) fn apple_button_mask(buttons: u8) -> u8 {
    let swapped = ((buttons & BUTTON_MIDDLE) << 1) | ((buttons & BUTTON_RIGHT) >> 1);
    (buttons & !BUTTONS_SWAPPED) | swapped
}

/// Split a standard RFB pointer mask into the held buttons (standard
/// numbering) and the Apple point deltas for any wheel bits it carries.
///
/// Positive vertical deltas scroll up and positive horizontal deltas scroll
/// left, matching Apple's screen-sharing convention (and RFC 8.1.1's
/// `0x08`/`0x10`/`0x20`/`0x40` scroll mask table).
pub(crate) fn split_pointer_mask(buttons: u8) -> (u8, Option<(i32, i32)>) {
    let base = buttons & !WHEEL_MASK;
    let wheel = buttons & WHEEL_MASK;
    if wheel == 0 {
        return (base, None);
    }
    let mut delta_x = 0;
    let mut delta_y = 0;
    if wheel & WHEEL_UP != 0 {
        delta_y += POINTS_PER_NOTCH;
    }
    if wheel & WHEEL_DOWN != 0 {
        delta_y -= POINTS_PER_NOTCH;
    }
    if wheel & WHEEL_LEFT != 0 {
        delta_x += POINTS_PER_NOTCH;
    }
    if wheel & WHEEL_RIGHT != 0 {
        delta_x -= POINTS_PER_NOTCH;
    }
    (base, Some((delta_x, delta_y)))
}

/// Standard `0x05` PointerEvent with an already translated Apple mask.
pub(crate) fn build_pointer_event(x: u16, y: u16, apple_buttons: u8) -> [u8; 6] {
    let mut msg = [0u8; 6];
    msg[0] = 5;
    msg[1] = apple_buttons;
    msg[2..4].copy_from_slice(&x.to_be_bytes());
    msg[4..6].copy_from_slice(&y.to_be_bytes());
    msg
}

/// Build an Apple `0x17` version 1 kind 11 ScrollWheel message.
///
/// Layout (all fields big-endian, horizontal axis first):
/// `17 00 | u16 54 | u16 1 | u16 11 | i16 line x,y,z | i32 16.16 line x,y,z |
/// i32 point x,y,z | u32 scroll phase | u32 momentum phase | u32 scroll
/// count | u32 flags | u16 x | u16 y`. Phases, scroll count and flags are
/// zero for a discrete mouse-wheel notch; Screen Sharing.app sets the
/// `continuous` flag only for trackpad deltas.
pub(crate) fn build_scroll_wheel_message(
    x: u16,
    y: u16,
    delta_x: i32,
    delta_y: i32,
) -> [u8; SCROLL_WHEEL_BYTES] {
    let mut msg = [0u8; SCROLL_WHEEL_BYTES];
    msg[0] = 0x17;
    msg[2..4].copy_from_slice(&SCROLL_WHEEL_REST_LEN.to_be_bytes());
    msg[4..6].copy_from_slice(&1u16.to_be_bytes());
    msg[6..8].copy_from_slice(&SCROLL_WHEEL_KIND.to_be_bytes());

    let axes = [delta_x, delta_y, 0];
    let mut offset = 8;
    for points in axes {
        let lines =
            (points / POINTS_PER_LINE).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        msg[offset..offset + 2].copy_from_slice(&lines.to_be_bytes());
        offset += 2;
    }
    for points in axes {
        let fixed = ((i64::from(points) * 65_536) / i64::from(POINTS_PER_LINE))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        msg[offset..offset + 4].copy_from_slice(&fixed.to_be_bytes());
        offset += 4;
    }
    for points in axes {
        msg[offset..offset + 4].copy_from_slice(&points.to_be_bytes());
        offset += 4;
    }
    // scroll phase, momentum phase, scroll count and flags stay zero.
    offset += 16;
    msg[offset..offset + 2].copy_from_slice(&x.to_be_bytes());
    msg[offset + 2..offset + 4].copy_from_slice(&y.to_be_bytes());
    debug_assert_eq!(offset + 4, SCROLL_WHEEL_BYTES);
    msg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_button_mask_swaps_middle_and_right() {
        assert_eq!(apple_button_mask(0x00), 0x00);
        assert_eq!(apple_button_mask(0x01), 0x01); // left
        assert_eq!(apple_button_mask(0x04), 0x02); // standard right -> Apple right
        assert_eq!(apple_button_mask(0x02), 0x04); // standard middle -> Apple middle
        assert_eq!(apple_button_mask(0x05), 0x03); // left+right
        assert_eq!(apple_button_mask(0x07), 0x07); // all three
        assert_eq!(apple_button_mask(0x80), 0x80); // back button
    }

    #[test]
    fn wheel_bits_become_apple_point_deltas_in_both_axes() {
        assert_eq!(split_pointer_mask(0), (0, None));
        assert_eq!(split_pointer_mask(0x01), (0x01, None));
        assert_eq!(split_pointer_mask(0x08), (0, Some((0, 10))));
        assert_eq!(split_pointer_mask(0x10), (0, Some((0, -10))));
        assert_eq!(split_pointer_mask(0x20), (0, Some((10, 0))));
        assert_eq!(split_pointer_mask(0x40), (0, Some((-10, 0))));
        // Held buttons survive a notch; the notch never becomes a held bit.
        assert_eq!(split_pointer_mask(0x05 | 0x10), (0x05, Some((0, -10))));
    }

    #[test]
    fn scroll_wheel_message_matches_apple_layout() {
        let msg = build_scroll_wheel_message(0x0123, 0x0456, 0, -10);
        assert_eq!(msg.len(), SCROLL_WHEEL_BYTES);
        assert_eq!(
            &msg[0..8],
            &[0x17, 0x00, 0x00, 0x36, 0x00, 0x01, 0x00, 0x0b]
        );
        // i16 line deltas x, y, z: one line down.
        assert_eq!(&msg[8..14], &[0, 0, 0xff, 0xff, 0, 0]);
        // i32 16.16 line deltas: -1.0 line on y.
        assert_eq!(&msg[14..26], &[0, 0, 0, 0, 0xff, 0xff, 0, 0, 0, 0, 0, 0]);
        // i32 point deltas: -10 points on y.
        assert_eq!(
            &msg[26..38],
            &[0, 0, 0, 0, 0xff, 0xff, 0xff, 0xf6, 0, 0, 0, 0]
        );
        // phase, momentum phase, scroll count, flags are zero.
        assert_eq!(&msg[38..54], &[0u8; 16]);
        assert_eq!(&msg[54..58], &[0x01, 0x23, 0x04, 0x56]);
    }

    #[test]
    fn horizontal_and_up_scrolls_put_the_horizontal_axis_first() {
        let left = build_scroll_wheel_message(10, 20, 10, 0);
        assert_eq!(&left[8..10], &1i16.to_be_bytes()); // +1 line x
        assert_eq!(&left[10..12], &0i16.to_be_bytes()); // y
        assert_eq!(&left[14..18], &65_536i32.to_be_bytes());
        assert_eq!(&left[26..30], &10i32.to_be_bytes());
        let right = build_scroll_wheel_message(10, 20, -30, 0);
        assert_eq!(&right[8..10], &(-3i16).to_be_bytes());
        assert_eq!(&right[26..30], &(-30i32).to_be_bytes());
    }
}

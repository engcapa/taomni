pub(super) fn focus_x11_window(xid: u32) -> Result<(), String> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        CLIENT_MESSAGE_EVENT, ClientMessageData, ClientMessageEvent, ConfigureWindowAux,
        ConnectionExt as _, EventMask, InputFocus, StackMode,
    };

    let (conn, screen_num) = x11rb::connect(None).map_err(|_| "window_focus_failed".to_string())?;
    let screen = &conn.setup().roots[screen_num];
    let _ = conn.map_window(xid);
    let _ = conn.configure_window(xid, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    if let Ok(reply) = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW") {
        if let Ok(atom_reply) = reply.reply() {
            let event = ClientMessageEvent {
                response_type: CLIENT_MESSAGE_EVENT,
                format: 32,
                sequence: 0,
                window: xid,
                type_: atom_reply.atom,
                data: ClientMessageData::from([2u32, x11rb::CURRENT_TIME, 0, 0, 0]),
            };
            let _ = conn.send_event(
                false,
                screen.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            );
        }
    }
    conn.set_input_focus(InputFocus::PARENT, xid, x11rb::CURRENT_TIME)
        .map_err(|_| "window_focus_failed".to_string())?
        .check()
        .map_err(|_| "window_focus_failed".to_string())?;
    conn.flush()
        .map_err(|_| "window_focus_failed".to_string())?;
    Ok(())
}

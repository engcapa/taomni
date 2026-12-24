use crate::clipboard::ClipboardFormats;
use crate::clipboard::ExtendedClipboardMsg;
use crate::encodings::DecodedCursor;
use crate::encodings::DecodedPointerPosition;
use crate::encodings::HextileState;
use crate::encodings::ZrleDecoder;
use crate::framebuffer::FbRect;
use crate::framebuffer::SharedFramebuffer;
use crate::limits::DecodeLimits;
use crate::pixel::PixelConverter;
use crate::pixel::PixelFormat;
use crate::policy::VncSecurityPolicy;
use crate::rfb::security::AesEax;
use crate::rfb::security::RsaAesIo;
use crate::rfb::stream::ReadBuffer;
use crate::rfb::stream::RuntimeStats;
use crate::tight::TightDecoder;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::Mutex;

#[derive(Debug)]
pub struct ServerInit {
    pub width: u16,
    pub height: u16,
    pub name: String,
}

pub struct RfbConnection {
    pub(super) stream: TcpStream,
    pub(super) secure_io: Option<RsaAesIo>,
    pub width: u16,
    pub height: u16,
    pub name: String,
    pub security_type: Option<u8>,
    /// Authoritative RGBA framebuffer shared with the relay, which reads the
    /// newest pixels of damaged regions when the WebView is ready.
    pub(super) framebuffer: SharedFramebuffer,
    /// Reused per-rectangle decode target (`w*h*4`).
    pub(super) scratch: Vec<u8>,
    /// Userspace read buffer for the plaintext runtime stream. Decoders issue
    /// many 1-4 byte reads; without it each was a socket syscall.
    pub(super) read_buffer: ReadBuffer,
    pub(super) stats: RuntimeStats,
    pub(super) limits: DecodeLimits,
    pub(super) security_policy: VncSecurityPolicy,
    pub(super) pending_security: Option<PendingSecurity>,
    pub(super) outer_security_type: Option<u8>,
    /// Negotiated protocol minor version (3, 7, or 8).
    pub(super) proto_minor: u8,
    /// True when the server announced `RFB 003.889` (Apple Screen Sharing).
    pub(super) apple_rfb: bool,
    /// Hextile bg/fg carry across tiles per the RFB spec.
    pub(super) hextile_state: HextileState,
    /// ZRLE uses a single zlib stream for the whole session.
    pub(super) zrle_decoder: ZrleDecoder,
    /// Tight keeps four zlib streams for the whole session.
    pub(super) tight_decoder: TightDecoder,
    /// Wire pixel format of the rectangles currently being decoded.
    pub(super) pixel: PixelConverter,
    /// A SetPixelFormat the writer sent while no update was outstanding; the
    /// next FramebufferUpdate is the first one in that format.
    pub(super) pending_pixel_format: Arc<Mutex<Option<PixelFormat>>>,
    /// ClientInit shared flag (RealVNC `Shared`, default true).
    pub(super) shared: bool,
}

#[derive(Debug, Clone)]
pub(crate) enum PendingSecurity {
    V33(u32),
    Selected(u8),
}

pub struct RfbWriter {
    pub(super) stream: TcpStream,
    pub(super) secure_output: Option<AesEax>,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) pending_pixel_format: Arc<Mutex<Option<PixelFormat>>>,
    pub(super) apple_rfb: bool,
}

#[derive(Debug)]
pub enum ServerMessage {
    FramebufferUpdate {
        /// Damaged framebuffer regions; pixels live in `RfbConnection::framebuffer()`.
        rects: Vec<FbRect>,
        cursor: Option<DecodedCursor>,
        pointer_pos: Option<DecodedPointerPosition>,
    },
    SetColourMapEntries,
    Bell,
    ServerCutText {
        text: String,
    },
    ExtendedClipboard(ExtendedClipboardMsg),
    /// Apple Screen Sharing `0x14` MiscStatus cmd=2 (remote pasteboard changed).
    AppleClipboardChanged,
    /// Apple Screen Sharing `0x1f` ClipboardSend decoded text/rich flavors.
    AppleClipboardData(ClipboardFormats),
}

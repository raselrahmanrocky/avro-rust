//! The JSON protocol exchanged between the Top Bar UI and the TSF service.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

/// The largest frame accepted from a Named Pipe peer, in bytes.
pub const MAX_FRAME: usize = 1024 * 1024;

/// What the engine should output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    /// English keys pass through unchanged.
    English,
    /// Logical-order Unicode Bengali.
    Unicode,
    /// Legacy visual-order ANSI.
    Ansi,
}

/// Which Bengali engine renders the keys in Unicode mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardLayout {
    /// Phonetic transliteration.
    Phonetic,
    /// A fixed keyboard layout.
    Fixed,
}

/// The Windows input profile paired with an engine state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsProfileKind {
    /// Avro Bengali phonetic profile.
    AvroPhonetic,
    /// Avro Bengali fixed-layout profile.
    AvroFixed,
    /// Avro ANSI profile, registered under en-US.
    AvroAnsi,
    /// The native US keyboard layout.
    SystemEnglish,
}

/// A message on `\\.\pipe\avro_rust_ipc`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcMessage {
    /// The UI changed the engine state and asks Windows to follow.
    SetEngineStateFromUi {
        /// Monotonic UI sequence number.
        seq_id: u64,
        /// The engine output mode.
        output_mode: OutputMode,
        /// The Bengali layout family.
        keyboard_layout: KeyboardLayout,
        /// The Windows profile that represents the state.
        target_profile: WindowsProfileKind,
    },
    /// Windows activated a profile, or the service saw a native switch.
    WindowsProfileActivated {
        /// The UI sequence number that caused the switch, when known.
        seq_id: u64,
        /// The newly active profile.
        activated_profile: WindowsProfileKind,
    },
    /// A focused document asks the UI for the current engine state.
    QueryCurrentState {
        /// Monotonic UI sequence number last observed by the service.
        seq_id: u64,
    },
    /// The UI answers with the resolved engine state.
    SyncStateResponse {
        /// Monotonic UI sequence number for this state snapshot.
        seq_id: u64,
        /// The current engine output mode.
        output_mode: OutputMode,
        /// The current layout family.
        keyboard_layout: KeyboardLayout,
    },
}

/// The Windows profile matching an engine state.
#[must_use]
pub fn resolve_target_profile(
    output_mode: OutputMode,
    keyboard_layout: KeyboardLayout,
) -> WindowsProfileKind {
    match output_mode {
        OutputMode::English => WindowsProfileKind::SystemEnglish,
        OutputMode::Unicode => match keyboard_layout {
            KeyboardLayout::Phonetic => WindowsProfileKind::AvroPhonetic,
            KeyboardLayout::Fixed => WindowsProfileKind::AvroFixed,
        },
        OutputMode::Ansi => WindowsProfileKind::AvroAnsi,
    }
}

/// Applies a Windows profile activation to the engine state, keeping the
/// layout family for ANSI and English profiles that do not encode it.
#[must_use]
pub fn apply_activated_profile(
    _current_output: OutputMode,
    current_layout: KeyboardLayout,
    activated: WindowsProfileKind,
) -> (OutputMode, KeyboardLayout) {
    match activated {
        WindowsProfileKind::AvroPhonetic => (OutputMode::Unicode, KeyboardLayout::Phonetic),
        WindowsProfileKind::AvroFixed => (OutputMode::Unicode, KeyboardLayout::Fixed),
        WindowsProfileKind::AvroAnsi => (OutputMode::Ansi, current_layout),
        WindowsProfileKind::SystemEnglish => (OutputMode::English, current_layout),
    }
}

/// Serializes one message with a little-endian 32-bit length prefix.
///
/// # Errors
///
/// When JSON serialization fails or the encoded frame exceeds [`MAX_FRAME`].
pub fn encode_frame(message: &IpcMessage) -> io::Result<Vec<u8>> {
    let payload = serde_json::to_vec(message).map_err(io::Error::other)?;
    if payload.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC frame is too large",
        ));
    }
    let length = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "IPC frame is too large"))?;
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Writes one length-prefixed JSON message.
///
/// # Errors
///
/// When serialization fails or the writer refuses the frame.
pub fn write_message<W: Write>(writer: &mut W, message: &IpcMessage) -> io::Result<()> {
    let frame = encode_frame(message)?;
    writer.write_all(&frame)?;
    writer.flush()
}

/// Reads one length-prefixed JSON message.
///
/// # Errors
///
/// When the peer closes the pipe, the frame length is invalid, or the payload
/// is not a valid message.
pub fn read_message<R: Read>(reader: &mut R) -> io::Result<IpcMessage> {
    let mut header = [0_u8; 4];
    reader.read_exact(&mut header)?;
    let length = u32::from_le_bytes(header) as usize;
    if length > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC frame is too large",
        ));
    }
    let mut payload = vec![0_u8; length];
    reader.read_exact(&mut payload)?;
    serde_json::from_slice(&payload).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_mapping_covers_every_state() {
        assert_eq!(
            resolve_target_profile(OutputMode::Unicode, KeyboardLayout::Phonetic),
            WindowsProfileKind::AvroPhonetic
        );
        assert_eq!(
            resolve_target_profile(OutputMode::Unicode, KeyboardLayout::Fixed),
            WindowsProfileKind::AvroFixed
        );
        assert_eq!(
            resolve_target_profile(OutputMode::Ansi, KeyboardLayout::Phonetic),
            WindowsProfileKind::AvroAnsi
        );
        assert_eq!(
            resolve_target_profile(OutputMode::Ansi, KeyboardLayout::Fixed),
            WindowsProfileKind::AvroAnsi
        );
        assert_eq!(
            resolve_target_profile(OutputMode::English, KeyboardLayout::Phonetic),
            WindowsProfileKind::SystemEnglish
        );
        assert_eq!(
            resolve_target_profile(OutputMode::English, KeyboardLayout::Fixed),
            WindowsProfileKind::SystemEnglish
        );
    }

    #[test]
    fn reverse_mapping_preserves_layout_for_ansi_and_english() {
        assert_eq!(
            apply_activated_profile(
                OutputMode::English,
                KeyboardLayout::Fixed,
                WindowsProfileKind::AvroPhonetic
            ),
            (OutputMode::Unicode, KeyboardLayout::Phonetic)
        );
        assert_eq!(
            apply_activated_profile(
                OutputMode::Ansi,
                KeyboardLayout::Phonetic,
                WindowsProfileKind::AvroFixed
            ),
            (OutputMode::Unicode, KeyboardLayout::Fixed)
        );
        assert_eq!(
            apply_activated_profile(
                OutputMode::Unicode,
                KeyboardLayout::Phonetic,
                WindowsProfileKind::AvroAnsi
            ),
            (OutputMode::Ansi, KeyboardLayout::Phonetic)
        );
        assert_eq!(
            apply_activated_profile(
                OutputMode::Ansi,
                KeyboardLayout::Fixed,
                WindowsProfileKind::AvroAnsi
            ),
            (OutputMode::Ansi, KeyboardLayout::Fixed)
        );
        assert_eq!(
            apply_activated_profile(
                OutputMode::Unicode,
                KeyboardLayout::Fixed,
                WindowsProfileKind::SystemEnglish
            ),
            (OutputMode::English, KeyboardLayout::Fixed)
        );
    }

    #[test]
    fn every_message_round_trips_through_a_frame() {
        let messages = [
            IpcMessage::SetEngineStateFromUi {
                seq_id: 7,
                output_mode: OutputMode::Ansi,
                keyboard_layout: KeyboardLayout::Fixed,
                target_profile: WindowsProfileKind::AvroAnsi,
            },
            IpcMessage::WindowsProfileActivated {
                seq_id: 7,
                activated_profile: WindowsProfileKind::AvroPhonetic,
            },
            IpcMessage::QueryCurrentState { seq_id: 7 },
            IpcMessage::SyncStateResponse {
                seq_id: 8,
                output_mode: OutputMode::English,
                keyboard_layout: KeyboardLayout::Phonetic,
            },
        ];
        for message in messages {
            let frame = encode_frame(&message).expect("encodes");
            let mut reader = frame.as_slice();
            assert_eq!(read_message(&mut reader).expect("decodes"), message);
            assert!(reader.is_empty());
        }
    }

    #[test]
    fn an_oversized_frame_is_refused() {
        let oversized = ((MAX_FRAME as u32) + 1).to_le_bytes();
        let mut reader = oversized.as_slice();
        let error = read_message(&mut reader).expect_err("refuses an oversized frame");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}

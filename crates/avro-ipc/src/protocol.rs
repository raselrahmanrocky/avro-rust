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
    /// The single Avro Bengali profile, `Avro Keyboard - Bangla`.
    ///
    /// It serves Unicode and ANSI output: the profile stays active in ANSI so
    /// the TSF service can emit the legacy bytes itself.
    AvroBangla,
    /// The native US keyboard layout, used for English output.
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
///
/// Both Bengali output modes use the Avro Bangla profile: TSF handles ANSI
/// itself instead of handing those keys to the low-level hook through the
/// native US keyboard. English remains on the native US layout.
#[must_use]
pub fn resolve_target_profile(
    output_mode: OutputMode,
    _keyboard_layout: KeyboardLayout,
) -> WindowsProfileKind {
    match output_mode {
        OutputMode::Unicode | OutputMode::Ansi => WindowsProfileKind::AvroBangla,
        OutputMode::English => WindowsProfileKind::SystemEnglish,
    }
}

/// Applies a Windows profile activation to the engine state, keeping the
/// layout family because the single Bangla profile does not encode it.
///
/// Activating the Avro Bangla profile preserves the current Bengali output
/// mode: ANSI stays ANSI so selecting the profile does not silently reset it
/// to Unicode, while a current English state becomes Unicode. Activating the
/// native US keyboard always means English.
#[must_use]
pub fn apply_activated_profile(
    current_output: OutputMode,
    current_layout: KeyboardLayout,
    activated: WindowsProfileKind,
) -> (OutputMode, KeyboardLayout) {
    match activated {
        WindowsProfileKind::AvroBangla => {
            let output_mode = match current_output {
                OutputMode::Ansi => OutputMode::Ansi,
                OutputMode::Unicode | OutputMode::English => OutputMode::Unicode,
            };
            (output_mode, current_layout)
        }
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
        for layout in [KeyboardLayout::Phonetic, KeyboardLayout::Fixed] {
            assert_eq!(
                resolve_target_profile(OutputMode::Unicode, layout),
                WindowsProfileKind::AvroBangla
            );
            // ANSI is served by the TSF text service, not by the hook.
            assert_eq!(
                resolve_target_profile(OutputMode::Ansi, layout),
                WindowsProfileKind::AvroBangla
            );
            assert_eq!(
                resolve_target_profile(OutputMode::English, layout),
                WindowsProfileKind::SystemEnglish
            );
        }
    }

    #[test]
    fn reverse_mapping_preserves_layout_for_every_profile() {
        for layout in [KeyboardLayout::Phonetic, KeyboardLayout::Fixed] {
            assert_eq!(
                apply_activated_profile(
                    OutputMode::English,
                    layout,
                    WindowsProfileKind::AvroBangla
                ),
                (OutputMode::Unicode, layout)
            );
            assert_eq!(
                apply_activated_profile(
                    OutputMode::Unicode,
                    layout,
                    WindowsProfileKind::AvroBangla
                ),
                (OutputMode::Unicode, layout)
            );
            // Activating the Avro profile keeps an active ANSI mode instead of
            // resetting it to Unicode.
            assert_eq!(
                apply_activated_profile(OutputMode::Ansi, layout, WindowsProfileKind::AvroBangla),
                (OutputMode::Ansi, layout)
            );
            assert_eq!(
                apply_activated_profile(
                    OutputMode::Unicode,
                    layout,
                    WindowsProfileKind::SystemEnglish
                ),
                (OutputMode::English, layout)
            );
            assert_eq!(
                apply_activated_profile(
                    OutputMode::Ansi,
                    layout,
                    WindowsProfileKind::SystemEnglish
                ),
                (OutputMode::English, layout)
            );
            // English on the native US keyboard already.
            assert_eq!(
                apply_activated_profile(
                    OutputMode::English,
                    layout,
                    WindowsProfileKind::SystemEnglish
                ),
                (OutputMode::English, layout)
            );
        }
    }

    #[test]
    fn ansi_round_trips_through_the_bangla_profile_without_a_mode_reset() {
        for layout in [KeyboardLayout::Phonetic, KeyboardLayout::Fixed] {
            let target = resolve_target_profile(OutputMode::Ansi, layout);
            assert_eq!(target, WindowsProfileKind::AvroBangla);
            assert_eq!(
                apply_activated_profile(OutputMode::Ansi, layout, target),
                (OutputMode::Ansi, layout)
            );
        }
    }

    #[test]
    fn every_message_round_trips_through_a_frame() {
        let messages = [
            IpcMessage::SetEngineStateFromUi {
                seq_id: 7,
                output_mode: OutputMode::Ansi,
                keyboard_layout: KeyboardLayout::Fixed,
                target_profile: WindowsProfileKind::SystemEnglish,
            },
            IpcMessage::WindowsProfileActivated {
                seq_id: 7,
                activated_profile: WindowsProfileKind::AvroBangla,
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

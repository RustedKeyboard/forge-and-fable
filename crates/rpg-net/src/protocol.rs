use iroh::endpoint::{Connection, ConnectionError, RecvStream, SendStream};
use rpg_core::{
    CampaignState, CharacterSheet, GameEvent, GameEventPayload, LevelUpSpec, RestKind, RollMode,
    RollOutcome,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::NetError;
use crate::identity::PeerId;

/// Multiplexed QUIC application wire protocol version.
pub const WIRE_PROTOCOL_VERSION: u16 = 1;

/// Maximum serialized payload size for Control channel frames (256 KiB).
pub const MAX_CONTROL_FRAME_BYTES: usize = 256 * 1024;

/// Maximum serialized payload size for Event channel frames (4 MiB, allows full campaign snapshots).
pub const MAX_EVENT_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Maximum serialized payload size for Narrative streaming frames (64 KiB).
pub const MAX_NARRATIVE_FRAME_BYTES: usize = 64 * 1024;

/// Maximum total binary size of a SceneArt transfer (12 MiB).
pub const MAX_SCENE_ART_BYTES: usize = 12 * 1024 * 1024;

/// Chunk size used when streaming SceneArt bytes over dedicated QUIC unidirectional streams.
pub const SCENE_ART_CHUNK_BYTES: usize = 64 * 1024;

/// 1-byte channel discriminator written at the start of every QUIC stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum StreamKind {
    /// Bidirectional control stream (handshake, roster, intents, party chat, reconnect).
    Control = 0x01,
    /// Unidirectional Host -> Guest authoritative append-only `GameEvent` / snapshot stream.
    Event = 0x02,
    /// Unidirectional Host -> Guest live LLM narrative delta & synced 3D dice stream.
    Narrative = 0x03,
    /// Dedicated unidirectional Host -> Guest binary stream per generated scene art image.
    SceneArt = 0x04,
}

impl StreamKind {
    pub fn from_u8(v: u8) -> Result<Self, NetError> {
        match v {
            0x01 => Ok(Self::Control),
            0x02 => Ok(Self::Event),
            0x03 => Ok(Self::Narrative),
            0x04 => Ok(Self::SceneArt),
            other => Err(NetError::Protocol(format!(
                "unknown QUIC stream kind byte: 0x{other:02x}"
            ))),
        }
    }
}

/// Live presence state of a party member at the multiplayer table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerPresence {
    pub peer_id: PeerId,
    pub display_name: String,
    pub character_id: Option<String>,
    pub character_name: Option<String>,
    pub is_host: bool,
    pub connected: bool,
    pub ready: bool,
    pub ping_ms: Option<u32>,
}

/// Queued player intent during Exploration gathering or active Combat turn submission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPartyIntent {
    pub peer_id: PeerId,
    pub character_id: String,
    pub character_name: String,
    pub intent_text: String,
    pub ready: bool,
    pub submitted_at_epoch_s: i64,
}

/// Governs how the Host collects player intents before calling the DM LLM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnInputMode {
    /// Exploration: all party members may submit intents; Host triggers turn once ready.
    ExplorationGather,
    /// Combat: strictly gated to the active combatant's owner (or Host override).
    CombatStrictInitiative,
}

/// Catch-up synchronization mode chosen by the Host upon `JoinTable` or `ReconnectFromSeq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncKind {
    /// Incremental append-only events strictly after `from_seq`.
    Delta,
    /// Full `CampaignState` + active timeline snapshot (fresh join or post-rewind catch-up).
    FullSnapshot,
}

/// Machine-readable rejection reason sent in `ServerControl::JoinRejected`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectCode {
    TableFull,
    VersionMismatch,
    InvalidCharacter,
    Unauthorized,
    CampaignNotLoaded,
    ReconnectSequenceInvalid,
}

/// Control messages sent from Guest -> Host over the bidirectional `Control` stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientControl {
    JoinTable {
        protocol_version: u16,
        display_name: String,
        character: Option<CharacterSheet>,
        existing_character_id: Option<String>,
    },
    ReconnectFromSeq {
        protocol_version: u16,
        display_name: String,
        character_id: Option<String>,
        last_seen_seq: u64,
    },
    SubmitIntent {
        turn_index: u64,
        character_id: String,
        intent_text: String,
    },
    SetReady {
        turn_index: u64,
        ready: bool,
    },
    SendPartyChat {
        text: String,
        in_character: bool,
    },
    RequestManualRoll {
        character_id: String,
        label: String,
        dice_expr: String,
        mode: RollMode,
    },
    RequestRest {
        character_id: String,
        kind: RestKind,
        hit_dice_to_spend: u8,
    },
    RequestLevelUp {
        character_id: String,
        spec: LevelUpSpec,
    },
    LeaveTable {
        reason: Option<String>,
    },
    Ping {
        nonce: u64,
    },
}

/// Control messages sent from Host -> Guest over the bidirectional `Control` stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerControl {
    JoinAccepted {
        campaign_id: String,
        campaign_title: String,
        assigned_character_id: String,
        host_peer_id: PeerId,
        current_seq: u64,
        party_roster: Vec<PeerPresence>,
    },
    JoinRejected {
        code: RejectCode,
        reason: String,
    },
    SyncState {
        sync_kind: SyncKind,
        from_seq: u64,
        to_seq: u64,
    },
    RosterUpdated {
        roster: Vec<PeerPresence>,
    },
    IntentQueueUpdated {
        turn_index: u64,
        mode: TurnInputMode,
        intents: Vec<PendingPartyIntent>,
        active_combatant_id: Option<String>,
    },
    PartyChatBroadcast {
        message_id: String,
        sender_peer_id: PeerId,
        sender_name: String,
        character_name: Option<String>,
        text: String,
        in_character: bool,
        timestamp_epoch_s: i64,
    },
    ActionRejected {
        code: String,
        reason: String,
    },
    HostOverrideNotice {
        skipped_character_id: String,
        reason: String,
    },
    SessionClosed {
        reason: String,
    },
    Pong {
        nonce: u64,
    },
}

/// Authoritative event log replication frames sent over the unidirectional `Event` stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventFrame {
    Append {
        event: Box<GameEvent>,
    },
    Batch {
        events: Vec<GameEvent>,
    },
    Snapshot {
        state: Box<CampaignState>,
        active_events: Vec<GameEvent>,
        last_seq: u64,
    },
    Rewound {
        restored_to_seq: u64,
        restored_turn_index: u64,
    },
}

/// Low-latency live narrative & synced 3D dice frames sent over the unidirectional `Narrative` stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NarrativeFrame {
    TurnStarted {
        campaign_id: String,
        turn_index: u64,
        is_regenerate: bool,
        active_speaker: Option<String>,
    },
    Delta {
        turn_index: u64,
        text: String,
    },
    Status {
        turn_index: u64,
        phase: String,
        message: String,
    },
    Adjudicated {
        turn_index: u64,
        engine_events: Vec<String>,
        rejected_tool_calls: Vec<String>,
    },
    DiceRolled {
        turn_index: u64,
        actor_id: String,
        label: String,
        outcome: RollOutcome,
    },
    TurnCompleted {
        turn_index: u64,
        last_seq: u64,
    },
    TurnCancelled {
        turn_index: u64,
        partial_narrative: String,
    },
    TurnError {
        turn_index: u64,
        code: String,
        message: String,
    },
}

/// Header sent at the beginning of a dedicated `SceneArt` unidirectional stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneArtHeader {
    pub prompt_hash: String,
    pub prompt: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub total_bytes: u32,
}

/// Completed SceneArt transfer received on the Guest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneArtPayload {
    pub header: SceneArtHeader,
    pub bytes: Vec<u8>,
}

/// Decision returned by [`plan_reconnect_sync`] for catching up a reconnecting Guest.
#[derive(Debug, Clone, PartialEq)]
pub enum ReconnectPlan {
    /// Guest can apply these strictly ordered delta events directly on top of `last_seen_seq`.
    Delta {
        from_seq: u64,
        to_seq: u64,
        events: Vec<GameEvent>,
    },
    /// Guest needs a full snapshot (first join, out-of-range seq, or a `TurnRewound` happened while away).
    FullSnapshot { to_seq: u64 },
}

/// Computes the safest catch-up synchronization plan for a Guest presenting `last_seen_seq`
/// against the Host's authoritative append-only `all_events` log.
pub fn plan_reconnect_sync(all_events: &[GameEvent], last_seen_seq: u64) -> ReconnectPlan {
    let latest_seq = all_events.last().map(|e| e.seq).unwrap_or(0);
    if last_seen_seq == 0 || last_seen_seq > latest_seq {
        return ReconnectPlan::FullSnapshot { to_seq: latest_seq };
    }
    if last_seen_seq == latest_seq {
        return ReconnectPlan::Delta {
            from_seq: last_seen_seq,
            to_seq: latest_seq,
            events: Vec::new(),
        };
    }

    // Verify `last_seen_seq` actually exists in our log.
    if !all_events.iter().any(|e| e.seq == last_seen_seq) {
        return ReconnectPlan::FullSnapshot { to_seq: latest_seq };
    }

    let missed: Vec<GameEvent> = all_events
        .iter()
        .filter(|e| e.seq > last_seen_seq)
        .cloned()
        .collect();

    // If a TurnRewound occurred while the Guest was disconnected, send a clean FullSnapshot
    // so the Guest's shadow mirror cannot diverge on reverted branches.
    let had_rewind = missed
        .iter()
        .any(|e| matches!(e.payload, GameEventPayload::TurnRewound { .. }));
    if had_rewind {
        return ReconnectPlan::FullSnapshot { to_seq: latest_seq };
    }

    ReconnectPlan::Delta {
        from_seq: last_seen_seq,
        to_seq: latest_seq,
        events: missed,
    }
}

// ============================================================================
// Length-Prefixed Binary Framing Primitives
// ============================================================================

pub async fn write_stream_kind<W: AsyncWrite + Unpin>(
    writer: &mut W,
    kind: StreamKind,
) -> Result<(), NetError> {
    writer
        .write_all(&[kind as u8])
        .await
        .map_err(|e| NetError::Protocol(format!("failed to write stream kind: {e}")))
}

pub async fn read_stream_kind<R: AsyncRead + Unpin>(reader: &mut R) -> Result<StreamKind, NetError> {
    let mut byte = [0u8; 1];
    reader
        .read_exact(&mut byte)
        .await
        .map_err(|e| NetError::Protocol(format!("failed to read stream kind: {e}")))?;
    StreamKind::from_u8(byte[0])
}

/// Writes a 4-byte big-endian length prefix followed by `payload`, enforcing `max_bytes`.
pub async fn write_raw_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &[u8],
    max_bytes: usize,
) -> Result<(), NetError> {
    if payload.len() > max_bytes {
        return Err(NetError::FrameTooLarge {
            actual: payload.len(),
            limit: max_bytes,
        });
    }
    let len = u32::try_from(payload.len()).map_err(|_| NetError::FrameTooLarge {
        actual: payload.len(),
        limit: max_bytes,
    })?;
    writer
        .write_all(&len.to_be_bytes())
        .await
        .map_err(|e| NetError::Protocol(format!("failed to write frame length: {e}")))?;
    writer
        .write_all(payload)
        .await
        .map_err(|e| NetError::Protocol(format!("failed to write frame body: {e}")))?;
    Ok(())
}

/// Reads a 4-byte big-endian length-prefixed frame, returning `Ok(None)` on clean EOF.
pub async fn read_raw_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, NetError> {
    let mut len_buf = [0u8; 4];
    let mut read_so_far = 0usize;
    while read_so_far < 4 {
        let n = reader
            .read(&mut len_buf[read_so_far..])
            .await
            .map_err(|e| NetError::Protocol(format!("failed to read frame length: {e}")))?;
        if n == 0 {
            if read_so_far == 0 {
                return Ok(None);
            }
            return Err(NetError::Protocol(
                "unexpected EOF inside 4-byte frame length header".into(),
            ));
        }
        read_so_far += n;
    }

    let len = u32::from_be_bytes(len_buf) as usize;
    if len > max_bytes {
        return Err(NetError::FrameTooLarge {
            actual: len,
            limit: max_bytes,
        });
    }

    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .map_err(|e| NetError::Protocol(format!("unexpected EOF reading frame body: {e}")))?;
    Ok(Some(buf))
}

pub async fn write_json_frame<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    value: &T,
    max_bytes: usize,
) -> Result<(), NetError> {
    let json = serde_json::to_vec(value)
        .map_err(|e| NetError::Serialization(format!("failed to serialize wire frame: {e}")))?;
    write_raw_frame(writer, &json, max_bytes).await
}

pub async fn read_json_frame<R: AsyncRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<T>, NetError> {
    let Some(bytes) = read_raw_frame(reader, max_bytes).await? else {
        return Ok(None);
    };
    let parsed = serde_json::from_slice(&bytes)
        .map_err(|e| NetError::Serialization(format!("failed to deserialize wire frame: {e}")))?;
    Ok(Some(parsed))
}

// ============================================================================
// Multiplexed QUIC Channel Wrappers
// ============================================================================

/// Bidirectional QUIC `Control` channel between a Guest and the Host.
pub struct ControlChannel {
    send: SendStream,
    recv: RecvStream,
}

pub struct ControlSender {
    send: SendStream,
}

pub struct ControlReceiver {
    recv: RecvStream,
}

impl ControlChannel {
    /// Guest opens the primary bidirectional `Control` stream and writes the `StreamKind::Control` header.
    pub async fn open_guest(conn: &Connection) -> Result<Self, NetError> {
        let (mut send, recv) = conn
            .open_bi()
            .await
            .map_err(|e| NetError::Quic(format!("failed to open QUIC Control stream: {e}")))?;
        write_stream_kind(&mut send, StreamKind::Control).await?;
        Ok(Self { send, recv })
    }

    /// Host accepts the Guest's bidirectional `Control` stream and validates its `StreamKind` byte.
    pub async fn accept_host(conn: &Connection) -> Result<Self, NetError> {
        let (send, mut recv) = conn
            .accept_bi()
            .await
            .map_err(|e| NetError::Quic(format!("failed to accept QUIC Control stream: {e}")))?;
        let kind = read_stream_kind(&mut recv).await?;
        if kind != StreamKind::Control {
            return Err(NetError::Protocol(format!(
                "expected bidirectional Control stream, got {kind:?}"
            )));
        }
        Ok(Self { send, recv })
    }

    pub fn split(self) -> (ControlSender, ControlReceiver) {
        (
            ControlSender { send: self.send },
            ControlReceiver { recv: self.recv },
        )
    }

    pub async fn send_client(&mut self, msg: &ClientControl) -> Result<(), NetError> {
        write_json_frame(&mut self.send, msg, MAX_CONTROL_FRAME_BYTES).await
    }

    pub async fn recv_client(&mut self) -> Result<Option<ClientControl>, NetError> {
        read_json_frame(&mut self.recv, MAX_CONTROL_FRAME_BYTES).await
    }

    pub async fn send_server(&mut self, msg: &ServerControl) -> Result<(), NetError> {
        write_json_frame(&mut self.send, msg, MAX_CONTROL_FRAME_BYTES).await
    }

    pub async fn recv_server(&mut self) -> Result<Option<ServerControl>, NetError> {
        read_json_frame(&mut self.recv, MAX_CONTROL_FRAME_BYTES).await
    }

    pub fn finish(&mut self) -> Result<(), NetError> {
        self.send
            .finish()
            .map_err(|e| NetError::Quic(format!("failed to finish Control stream: {e}")))
    }
}

impl ControlSender {
    pub async fn send_client(&mut self, msg: &ClientControl) -> Result<(), NetError> {
        write_json_frame(&mut self.send, msg, MAX_CONTROL_FRAME_BYTES).await
    }

    pub async fn send_server(&mut self, msg: &ServerControl) -> Result<(), NetError> {
        write_json_frame(&mut self.send, msg, MAX_CONTROL_FRAME_BYTES).await
    }

    pub fn finish(&mut self) -> Result<(), NetError> {
        self.send
            .finish()
            .map_err(|e| NetError::Quic(format!("failed to finish ControlSender: {e}")))
    }
}

impl ControlReceiver {
    pub async fn recv_client(&mut self) -> Result<Option<ClientControl>, NetError> {
        read_json_frame(&mut self.recv, MAX_CONTROL_FRAME_BYTES).await
    }

    pub async fn recv_server(&mut self) -> Result<Option<ServerControl>, NetError> {
        read_json_frame(&mut self.recv, MAX_CONTROL_FRAME_BYTES).await
    }
}

/// Host -> Guest unidirectional `Event` stream sender.
pub struct EventStreamSender {
    send: SendStream,
}

impl EventStreamSender {
    pub async fn open_host(conn: &Connection) -> Result<Self, NetError> {
        let mut send = conn
            .open_uni()
            .await
            .map_err(|e| NetError::Quic(format!("failed to open QUIC Event stream: {e}")))?;
        write_stream_kind(&mut send, StreamKind::Event).await?;
        Ok(Self { send })
    }

    pub async fn send(&mut self, frame: &EventFrame) -> Result<(), NetError> {
        write_json_frame(&mut self.send, frame, MAX_EVENT_FRAME_BYTES).await
    }

    pub fn finish(&mut self) -> Result<(), NetError> {
        self.send
            .finish()
            .map_err(|e| NetError::Quic(format!("failed to finish Event stream: {e}")))
    }
}

/// Guest-side receiver for the Host's unidirectional `Event` stream.
pub struct EventStreamReceiver {
    recv: RecvStream,
}

impl EventStreamReceiver {
    pub async fn recv(&mut self) -> Result<Option<EventFrame>, NetError> {
        read_json_frame(&mut self.recv, MAX_EVENT_FRAME_BYTES).await
    }
}

/// Host -> Guest unidirectional `Narrative` stream sender.
pub struct NarrativeStreamSender {
    send: SendStream,
}

impl NarrativeStreamSender {
    pub async fn open_host(conn: &Connection) -> Result<Self, NetError> {
        let mut send = conn
            .open_uni()
            .await
            .map_err(|e| NetError::Quic(format!("failed to open QUIC Narrative stream: {e}")))?;
        write_stream_kind(&mut send, StreamKind::Narrative).await?;
        Ok(Self { send })
    }

    pub async fn send(&mut self, frame: &NarrativeFrame) -> Result<(), NetError> {
        write_json_frame(&mut self.send, frame, MAX_NARRATIVE_FRAME_BYTES).await
    }

    pub fn finish(&mut self) -> Result<(), NetError> {
        self.send
            .finish()
            .map_err(|e| NetError::Quic(format!("failed to finish Narrative stream: {e}")))
    }
}

/// Guest-side receiver for a Host unidirectional `Narrative` stream.
pub struct NarrativeStreamReceiver {
    recv: RecvStream,
}

impl NarrativeStreamReceiver {
    pub async fn recv(&mut self) -> Result<Option<NarrativeFrame>, NetError> {
        read_json_frame(&mut self.recv, MAX_NARRATIVE_FRAME_BYTES).await
    }
}

/// Dedicated Host -> Guest `SceneArt` transfer over an isolated unidirectional QUIC stream,
/// preventing large PNG payloads from head-of-line blocking Control, Event, or Narrative traffic.
pub async fn send_scene_art_stream(
    conn: &Connection,
    header: &SceneArtHeader,
    bytes: &[u8],
) -> Result<(), NetError> {
    if bytes.len() > MAX_SCENE_ART_BYTES {
        return Err(NetError::FrameTooLarge {
            actual: bytes.len(),
            limit: MAX_SCENE_ART_BYTES,
        });
    }
    if bytes.len() != header.total_bytes as usize {
        return Err(NetError::Protocol(format!(
            "SceneArtHeader total_bytes ({}) does not match slice length ({})",
            header.total_bytes,
            bytes.len()
        )));
    }

    let mut send = conn
        .open_uni()
        .await
        .map_err(|e| NetError::Quic(format!("failed to open QUIC SceneArt stream: {e}")))?;
    write_stream_kind(&mut send, StreamKind::SceneArt).await?;
    write_json_frame(&mut send, header, MAX_CONTROL_FRAME_BYTES).await?;

    for chunk in bytes.chunks(SCENE_ART_CHUNK_BYTES) {
        write_raw_frame(&mut send, chunk, SCENE_ART_CHUNK_BYTES).await?;
    }
    send.finish()
        .map_err(|e| NetError::Quic(format!("failed to finish SceneArt stream: {e}")))?;
    Ok(())
}

/// Guest-side reassembly of a `SceneArt` unidirectional QUIC stream.
pub async fn recv_scene_art_stream(recv: &mut RecvStream) -> Result<SceneArtPayload, NetError> {
    let header: SceneArtHeader = read_json_frame(recv, MAX_CONTROL_FRAME_BYTES)
        .await?
        .ok_or_else(|| NetError::Protocol("SceneArt stream closed before header".into()))?;

    let expected = header.total_bytes as usize;
    if expected > MAX_SCENE_ART_BYTES {
        return Err(NetError::FrameTooLarge {
            actual: expected,
            limit: MAX_SCENE_ART_BYTES,
        });
    }

    let mut bytes = Vec::with_capacity(expected);
    while let Some(chunk) = read_raw_frame(recv, SCENE_ART_CHUNK_BYTES).await? {
        if bytes.len() + chunk.len() > expected {
            return Err(NetError::Protocol(format!(
                "SceneArt stream exceeded declared total_bytes ({expected})"
            )));
        }
        bytes.extend_from_slice(&chunk);
    }

    if bytes.len() != expected {
        return Err(NetError::Protocol(format!(
            "SceneArt stream truncated: expected {expected} bytes, got {}",
            bytes.len()
        )));
    }

    Ok(SceneArtPayload { header, bytes })
}

/// Demultiplexed incoming unidirectional QUIC stream on the Guest.
pub enum IncomingUniStream {
    Event(EventStreamReceiver),
    Narrative(NarrativeStreamReceiver),
    SceneArt(RecvStream),
}

/// Accepts the next unidirectional stream opened by the Host and routes it by `StreamKind`.
pub async fn accept_uni_stream(conn: &Connection) -> Result<Option<IncomingUniStream>, NetError> {
    let mut recv = match conn.accept_uni().await {
        Ok(r) => r,
        Err(ConnectionError::ApplicationClosed(_)) | Err(ConnectionError::LocallyClosed) => {
            return Ok(None)
        }
        Err(e) => return Err(NetError::Quic(format!("accept_uni failed: {e}"))),
    };

    let kind = read_stream_kind(&mut recv).await?;
    match kind {
        StreamKind::Event => Ok(Some(IncomingUniStream::Event(EventStreamReceiver { recv }))),
        StreamKind::Narrative => Ok(Some(IncomingUniStream::Narrative(
            NarrativeStreamReceiver { recv },
        ))),
        StreamKind::SceneArt => Ok(Some(IncomingUniStream::SceneArt(recv))),
        StreamKind::Control => Err(NetError::Protocol(
            "Control stream must be bidirectional, not unidirectional".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpg_core::{AudioCue, SceneDescriptor};

    fn dummy_event(seq: u64, turn_index: u64, payload: GameEventPayload) -> GameEvent {
        GameEvent {
            id: seq as i64,
            campaign_id: "camp_1".into(),
            seq,
            turn_index,
            timestamp_epoch_s: 1_700_000_000 + seq as i64,
            event_type: payload.event_type_name().into(),
            payload,
            narrative_text: None,
        }
    }

    #[tokio::test]
    async fn frame_size_limits_and_clean_eof() {
        let (mut tx, mut rx) = tokio::io::duplex(256);
        let oversized = vec![0u8; 1024];
        assert!(matches!(
            write_raw_frame(&mut tx, &oversized, 128).await,
            Err(NetError::FrameTooLarge {
                actual: 1024,
                limit: 128
            })
        ));

        let small = ClientControl::Ping { nonce: 42 };
        write_json_frame(&mut tx, &small, MAX_CONTROL_FRAME_BYTES)
            .await
            .unwrap();
        drop(tx);

        let decoded: Option<ClientControl> =
            read_json_frame(&mut rx, MAX_CONTROL_FRAME_BYTES)
                .await
                .unwrap();
        assert_eq!(decoded, Some(small));

        // Clean EOF returns Ok(None).
        let eof: Option<ClientControl> =
            read_json_frame(&mut rx, MAX_CONTROL_FRAME_BYTES)
                .await
                .unwrap();
        assert!(eof.is_none());
    }

    #[test]
    fn reconnect_sync_switches_to_full_snapshot_after_rewind() {
        let e1 = dummy_event(
            1,
            1,
            GameEventPayload::TurnNarrative {
                player_intent: "Open door".into(),
                narrative: "The door creaks open.".into(),
                scene: SceneDescriptor::default(),
                audio_cue: AudioCue::DoorCreak,
                quick_actions: vec![],
            },
        );
        let e2 = dummy_event(
            2,
            1,
            GameEventPayload::GoldChanged {
                character_id: "pc_1".into(),
                delta: 25,
            },
        );
        let e3 = dummy_event(
            3,
            2,
            GameEventPayload::GoldChanged {
                character_id: "pc_1".into(),
                delta: 10,
            },
        );

        // Normal catch-up from seq 1 -> Delta [e2, e3]
        let plan = plan_reconnect_sync(&[e1.clone(), e2.clone(), e3.clone()], 1);
        assert_eq!(
            plan,
            ReconnectPlan::Delta {
                from_seq: 1,
                to_seq: 3,
                events: vec![e2.clone(), e3.clone()],
            }
        );

        // Fresh join (seq 0) -> FullSnapshot
        assert_eq!(
            plan_reconnect_sync(&[e1.clone(), e2.clone()], 0),
            ReconnectPlan::FullSnapshot { to_seq: 2 }
        );

        // If a TurnRewound happened after Guest's last_seen_seq -> FullSnapshot!
        let e4_rewind = dummy_event(
            4,
            1,
            GameEventPayload::TurnRewound {
                reverted_turn_index: 2,
                restored_to_seq: 2,
                restored_turn_index: 1,
            },
        );
        assert_eq!(
            plan_reconnect_sync(&[e1, e2, e3, e4_rewind], 1),
            ReconnectPlan::FullSnapshot { to_seq: 4 }
        );
    }
}

use bytes::{BufMut, Bytes, BytesMut};

pub const WIRE_MAGIC: u16 = 0x4653;
pub const MSG_TYPE_MSG: u8 = 0x01;
pub const MSG_TYPE_ACK: u8 = 0x02;
pub const MSG_TYPE_FRAME: u8 = 0x03;
pub const MSG_TYPE_PING: u8 = 0x04;

pub const HEADER_LEN: usize = 12;
pub const MAX_FRAME_PAYLOAD: usize = 1200;
pub const FRAME_FLAG_IDR: u16 = 1 << 15;
pub const MAX_CHUNKS_PER_FRAME: usize = 0x7FFF;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    Idr = 1,
    P = 2,
}

impl FrameKind {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Idr => "IDR",
            Self::P => "P",
        }
    }
}

#[derive(Clone, Debug)]
pub struct NamedChunk {
    pub name: String,
    pub client_id: u8,
    pub slot: u8,
    pub frame_id: u32,
    pub kind: FrameKind,
    pub chunk_idx: u16,
    pub total_chunks: u16,
    pub wire: Bytes,
}

impl NamedChunk {
    pub fn describe(&self) -> String {
        format!(
            "{} [client={}, slot={}, frame={}, kind={}, {}/{}]",
            self.name,
            self.client_id,
            self.slot,
            self.frame_id,
            self.kind.tag(),
            self.chunk_idx + 1,
            self.total_chunks
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireHeader {
    pub magic: u16,
    pub msg_type: u8,
    pub client_id: u8,
    pub seq_or_frame: u32,
    pub part_or_total: u32,
}

impl WireHeader {
    pub fn encode_into(self, dst: &mut BytesMut) {
        dst.put_u16_le(self.magic);
        dst.put_u8(self.msg_type);
        dst.put_u8(self.client_id);
        dst.put_u32_le(self.seq_or_frame);
        dst.put_u32_le(self.part_or_total);
    }

    pub fn decode(buf: &[u8]) -> Option<Self> {
        if buf.len() < HEADER_LEN {
            return None;
        }
        let magic = u16::from_le_bytes([buf[0], buf[1]]);
        if magic != WIRE_MAGIC {
            return None;
        }
        Some(Self {
            magic,
            msg_type: buf[2],
            client_id: buf[3],
            seq_or_frame: u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]),
            part_or_total: u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
        })
    }
}

pub fn build_control_packet(msg_type: u8, client_id: u8, seq: u32, payload: &[u8]) -> Bytes {
    let mut buf = BytesMut::with_capacity(HEADER_LEN + payload.len());
    WireHeader {
        magic: WIRE_MAGIC,
        msg_type,
        client_id,
        seq_or_frame: seq,
        part_or_total: payload.len() as u32,
    }
    .encode_into(&mut buf);
    buf.put_slice(payload);
    buf.freeze()
}

pub fn build_ack_packet(client_id: u8, seq: u32) -> Bytes {
    build_control_packet(MSG_TYPE_ACK, client_id, seq, &seq.to_le_bytes())
}

pub fn chunk_encoded_frame(
    display_name: &str,
    client_id: u8,
    slot: u8,
    frame_id: u32,
    kind: FrameKind,
    encoded_bytes: &[u8],
) -> Vec<NamedChunk> {
    let raw_total = encoded_bytes.len().div_ceil(MAX_FRAME_PAYLOAD).max(1);
    let total = raw_total.min(MAX_CHUNKS_PER_FRAME) as u16;
    let mut out = Vec::with_capacity(total as usize);

    for idx in 0..total {
        let start = (idx as usize) * MAX_FRAME_PAYLOAD;
        let end = if idx + 1 == total {
            encoded_bytes.len()
        } else {
            ((idx as usize) + 1) * MAX_FRAME_PAYLOAD
        };
        let slice = if start < encoded_bytes.len() {
            &encoded_bytes[start..end.min(encoded_bytes.len())]
        } else {
            &[]
        };

        let mut total_field = total as u32;
        if kind == FrameKind::Idr {
            total_field |= FRAME_FLAG_IDR as u32;
        }
        let part_or_total = ((idx as u32) << 16) | total_field;

        let mut buf = BytesMut::with_capacity(HEADER_LEN + slice.len());
        WireHeader {
            magic: WIRE_MAGIC,
            msg_type: MSG_TYPE_FRAME,
            client_id,
            seq_or_frame: frame_id,
            part_or_total,
        }
        .encode_into(&mut buf);
        buf.put_slice(slice);

        let name = format!(
            "fs_c{}_{}_{:08}_{}_{:03}of{:03}",
            client_id,
            display_name,
            frame_id,
            kind.tag(),
            idx + 1,
            total
        );

        out.push(NamedChunk {
            name,
            client_id,
            slot,
            frame_id,
            kind,
            chunk_idx: idx,
            total_chunks: total,
            wire: buf.freeze(),
        });
    }

    out
}

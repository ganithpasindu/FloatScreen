use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PhoneCommand {
    Hello {
        device: String,
        udp_port: Option<u16>,
    },
    List,
    Add {
        name: String,
        width: Option<u32>,
        height: Option<u32>,
        fps: Option<u32>,
    },
    Update {
        name: String,
        width: u32,
        height: u32,
        fps: u32,
    },
    On {
        name: String,
        display: Option<String>,
    },
    Off {
        name: String,
    },
    Remove {
        name: String,
    },
    Idr {
        name: String,
        reason: Option<String>,
    },
    KeyDown {
        code: u32,
    },
    KeyUp {
        code: u32,
    },
    Touch {
        x: f32,
        y: f32,
        action: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PcEvent {
    HelloAck {
        client_id: u8,
        ok: bool,
    },
    Status {
        ok: bool,
        action: String,
        message: String,
    },
    Displays {
        items: Vec<DisplaySummary>,
    },
    StreamStarted {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        fps: Option<u32>,
    },
    StreamStopped {
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    PeerCrashed {
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplaySummary {
    pub slot: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub active: bool,
    pub powered_on: bool,
    pub frames: u32,
}

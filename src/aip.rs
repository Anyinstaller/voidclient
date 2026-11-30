use std::fmt;

use toml::{Table, Value};

pub const MAX_FRAME_SIZE: usize = 1024 * 1024;
pub const CONNECT_TIMEOUT_SECONDS: f64 = 30.0;
pub const PIPE_ARGUMENT: &str = "--aip-pipe-name";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AipError(pub String);

impl AipError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for AipError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for AipError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallProgress {
    pub percent: u8,
    pub stage: String,
    pub current: Option<u64>,
    pub total: Option<u64>,
}

pub type Message = Table;

pub fn parse_pipe_argument(arguments: &[String]) -> Result<String, AipError> {
    let mut pipe_name = None;
    let mut index = 1;
    while index < arguments.len() {
        let argument = &arguments[index];
        if argument == PIPE_ARGUMENT {
            if pipe_name.is_some() {
                return Err(AipError::new(format!(
                    "{PIPE_ARGUMENT} may only be specified once"
                )));
            }
            index += 1;
            let value = arguments
                .get(index)
                .ok_or_else(|| AipError::new("--aip-pipe-name requires a value"))?;
            pipe_name = Some(value.clone());
        } else if let Some(value) = argument.strip_prefix("--aip-pipe-name=") {
            if pipe_name.is_some() {
                return Err(AipError::new(format!(
                    "{PIPE_ARGUMENT} may only be specified once"
                )));
            }
            pipe_name = Some(value.to_owned());
        }
        index += 1;
    }

    let pipe_name =
        pipe_name.ok_or_else(|| AipError::new("missing required --aip-pipe-name argument"))?;
    validate_pipe_name(&pipe_name)?;
    Ok(pipe_name)
}

pub fn validate_pipe_name(name: &str) -> Result<(), AipError> {
    let Some(session) = name
        .strip_prefix("aip-")
        .and_then(|rest| rest.strip_suffix("-client"))
    else {
        return Err(AipError::new(
            "pipe name must match aip-<32-to-128-hex>-client",
        ));
    };
    if !(32..=128).contains(&session.len()) || !session.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(AipError::new(
            "pipe name must match aip-<32-to-128-hex>-client",
        ));
    }
    Ok(())
}

pub fn pipe_path(name: &str) -> Result<String, AipError> {
    validate_pipe_name(name)?;
    Ok(format!(r"\\.\pipe\{name}"))
}

pub fn encode_frame(body: &[u8]) -> Result<Vec<u8>, AipError> {
    if !(1..=MAX_FRAME_SIZE).contains(&body.len()) {
        return Err(AipError::new(format!(
            "invalid frame body length: {}",
            body.len()
        )));
    }
    if body.last() == Some(&0) {
        return Err(AipError::new("frame body must not end with NUL"));
    }
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(body);
    Ok(frame)
}

pub fn parse_message(body: &[u8]) -> Result<Message, AipError> {
    if !(1..=MAX_FRAME_SIZE).contains(&body.len()) {
        return Err(AipError::new(format!(
            "invalid frame body length: {}",
            body.len()
        )));
    }
    if body.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(AipError::new("frame body must not start with a BOM"));
    }
    if body.last() == Some(&0) {
        return Err(AipError::new("frame body must not end with NUL"));
    }
    let text =
        std::str::from_utf8(body).map_err(|_| AipError::new("frame body is not valid UTF-8"))?;
    let document: Value =
        toml::from_str(text).map_err(|_| AipError::new("frame body is not valid TOML"))?;
    let table = document
        .as_table()
        .cloned()
        .ok_or_else(|| AipError::new("frame root must be a TOML table"))?;
    match table.get("type").and_then(Value::as_str) {
        Some(message_type) if !message_type.is_empty() => Ok(table),
        _ => Err(AipError::new(
            "frame is missing a non-empty string 'type' field",
        )),
    }
}

#[derive(Default)]
pub struct FrameBuffer {
    buffer: Vec<u8>,
}

impl FrameBuffer {
    pub fn feed(&mut self, data: &[u8]) -> Result<Vec<Message>, AipError> {
        self.buffer.extend_from_slice(data);
        let mut messages = Vec::new();
        loop {
            if self.buffer.len() < 4 {
                break;
            }
            let length =
                u32::from_le_bytes(self.buffer[..4].try_into().expect("four bytes")) as usize;
            if !(1..=MAX_FRAME_SIZE).contains(&length) {
                return Err(AipError::new(format!("invalid frame length: {length}")));
            }
            if self.buffer.len() < 4 + length {
                break;
            }
            let body = self.buffer[4..4 + length].to_vec();
            self.buffer.drain(..4 + length);
            messages.push(parse_message(&body)?);
        }
        Ok(messages)
    }
}

pub fn parse_progress(document: &Message) -> Option<InstallProgress> {
    let percent = document.get("percent")?.as_integer()?;
    let stage = document.get("stage")?.as_str()?;
    if !(0..=100).contains(&percent) || stage.is_empty() {
        return None;
    }

    let current = optional_non_negative(document.get("current"))?;
    let total = optional_non_negative(document.get("total"))?;
    if let (Some(current), Some(total)) = (current, total) {
        if current > total {
            return None;
        }
    }
    Some(InstallProgress {
        percent: percent as u8,
        stage: stage.to_owned(),
        current,
        total,
    })
}

fn optional_non_negative(value: Option<&Value>) -> Option<Option<u64>> {
    match value {
        None => Some(None),
        Some(value) => {
            let number = value.as_integer()?;
            if number < 0 {
                return None;
            }
            Some(Some(number as u64))
        }
    }
}

pub fn parse_install_finished(document: &Message) -> Result<(bool, String), AipError> {
    let success = document
        .get("success")
        .and_then(Value::as_bool)
        .ok_or_else(|| AipError::new("backend sent an invalid installFinished message"))?;
    let error = match document.get("error") {
        Some(Value::String(error)) => error.clone(),
        Some(_) | None => String::new(),
    };
    let error = if !success && error.is_empty() {
        "installation failed".to_owned()
    } else {
        error
    };
    Ok((success, error))
}

fn toml_string(value: &str) -> String {
    Value::String(value.to_owned()).to_string()
}

fn message(type_name: &str, fields: &[(&str, Value)]) -> Result<Vec<u8>, AipError> {
    let mut lines = vec![format!("type = {}", toml_string(type_name))];
    for (key, value) in fields {
        lines.push(format!("{key} = {value}"));
    }
    encode_frame(format!("{}\n", lines.join("\n")).as_bytes())
}

pub fn settings_payload(
    location: &str,
    start_menu: bool,
    desktop_shortcut: bool,
) -> Result<Vec<u8>, AipError> {
    let messages = [
        message(
            "setInstallLocation",
            &[("value", Value::String(location.to_owned()))],
        )?,
        message(
            "setCreateStartMenuFolder",
            &[("value", Value::Boolean(start_menu))],
        )?,
        message(
            "setCreateDesktopShortcut",
            &[("value", Value::Boolean(desktop_shortcut))],
        )?,
        message("startInstall", &[])?,
    ];
    Ok(messages.concat())
}

pub fn ready_to_exit_payload() -> Result<Vec<u8>, AipError> {
    message("readyToExit", &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip_accepts_split_reads() {
        let body = br#"type = "installFinished"
success = true
"#;
        let frame = encode_frame(body).unwrap();
        let mut buffer = FrameBuffer::default();
        assert!(buffer.feed(&frame[..2]).unwrap().is_empty());
        let messages = buffer.feed(&frame[2..]).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["type"].as_str(), Some("installFinished"));
        assert_eq!(messages[0]["success"].as_bool(), Some(true));
    }

    #[test]
    fn settings_payload_serializes_every_message() {
        let payload = settings_payload(r"C:\Apps\Example", true, false).unwrap();
        let mut buffer = FrameBuffer::default();
        let messages = buffer.feed(&payload).unwrap();
        assert_eq!(
            messages
                .iter()
                .map(|message| message["type"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "setInstallLocation",
                "setCreateStartMenuFolder",
                "setCreateDesktopShortcut",
                "startInstall"
            ]
        );
        assert_eq!(messages[0]["value"].as_str(), Some(r"C:\Apps\Example"));
        assert_eq!(messages[1]["value"].as_bool(), Some(true));
        assert_eq!(messages[2]["value"].as_bool(), Some(false));
    }

    #[test]
    fn progress_validation_matches_protocol_rules() {
        let document: Message = toml::from_str(
            r#"type = "installProgress"
stage = "extracting"
percent = 40
current = 400
total = 1000
"#,
        )
        .unwrap();
        assert_eq!(
            parse_progress(&document),
            Some(InstallProgress {
                percent: 40,
                stage: "extracting".to_owned(),
                current: Some(400),
                total: Some(1000),
            })
        );

        let mut invalid = document.clone();
        invalid.insert("percent".into(), Value::Integer(101));
        assert_eq!(parse_progress(&invalid), None);
        let mut invalid = document.clone();
        invalid.insert("percent".into(), Value::Integer(-1));
        assert_eq!(parse_progress(&invalid), None);
        let mut invalid = document.clone();
        invalid.insert("current".into(), Value::Integer(100));
        invalid.insert("total".into(), Value::Integer(50));
        assert_eq!(parse_progress(&invalid), None);
    }

    #[test]
    fn pipe_name_is_strict_but_unknown_arguments_are_ignored() {
        let name = "aip-0123456789abcdef0123456789abcdef-client";
        let args = vec![
            "client.exe".to_owned(),
            "--ignored".to_owned(),
            "x".to_owned(),
            "--aip-pipe-name".to_owned(),
            name.to_owned(),
        ];
        assert_eq!(parse_pipe_argument(&args).unwrap(), name);
        assert!(validate_pipe_name("aip-short-client").is_err());
        assert!(validate_pipe_name("aip-0123456789abcdef0123456789abcdef-backend").is_err());
    }

    #[test]
    fn malformed_frames_are_rejected() {
        assert!(parse_message(b"").is_err());
        assert!(parse_message(b"\xEF\xBB\xBFtype = \"x\"").is_err());
        assert!(parse_message(b"type = 1").is_err());
        assert!(FrameBuffer::default().feed(&0u32.to_le_bytes()).is_err());
        assert!(
            FrameBuffer::default()
                .feed(&((MAX_FRAME_SIZE + 1) as u32).to_le_bytes())
                .is_err()
        );
    }
}

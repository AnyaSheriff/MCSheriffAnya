//! Один сокет на экземпляр плагина. Ответы Java чередуются с вложенными
//! вызовами игрового API. У всего вызова общий срок, включая эти обращения.
use std::time::Duration;

#[cfg(unix)]
use std::{io::{self, Read, Write}, os::unix::net::UnixStream, time::Instant};

#[cfg(any(unix, test))]
const FRAME: usize = 1 << 20;
#[cfg(any(unix, test))]
const FIELD: usize = 256 << 10;
#[cfg(any(unix, test))]
const COUNT: usize = 8192;
#[cfg(any(unix, test))]
const BAD: &str = "неверный ответ от JVM";
const UNAVAILABLE: &str = "для jvm-plugins запусти совместимый server.jar под Linux или убери файл из списка";

#[cfg(any(unix, test))]
fn encode(fields: &[String]) -> Result<Vec<u8>, String> {
    if fields.is_empty() || fields.len() > COUNT { return Err(BAD.into()); }
    let mut buffer = vec![0; 4];
    buffer.extend_from_slice(&(fields.len() as u32).to_be_bytes());
    for field in fields {
        if field.len() > FIELD || buffer.len() + field.len() > FRAME {
            return Err("запрос к JVM слишком большой".into());
        }
        buffer.extend_from_slice(&(field.len() as u32).to_be_bytes());
        buffer.extend_from_slice(field.as_bytes());
    }
    let len = (buffer.len() - 4) as u32;
    buffer[..4].copy_from_slice(&len.to_be_bytes());
    Ok(buffer)
}

#[cfg(any(unix, test))]
fn decode(mut frame: &[u8]) -> Result<Vec<String>, String> {
    fn size(frame: &mut &[u8]) -> Result<usize, String> {
        let (bytes, rest) = frame.split_first_chunk::<4>().ok_or(BAD)?;
        *frame = rest;
        Ok(u32::from_be_bytes(*bytes) as usize)
    }
    if frame.len() > FRAME { return Err(BAD.into()); }
    let count = size(&mut frame)?;
    if count == 0 || count > COUNT || count > frame.len() / 4 { return Err(BAD.into()); }
    let mut fields = Vec::with_capacity(count);
    for _ in 0..count {
        let len = size(&mut frame)?;
        if len > FIELD { return Err(BAD.into()); }
        let (bytes, rest) = frame.split_at_checked(len).ok_or(BAD)?;
        frame = rest;
        fields.push(std::str::from_utf8(bytes).map_err(|_| BAD)?.to_owned());
    }
    if !frame.is_empty() { return Err(BAD.into()); }
    Ok(fields)
}

pub(super) struct Wire {
    #[cfg(unix)]
    stream: UnixStream,
}

#[cfg(not(unix))]
impl Wire {
    pub fn connect() -> Result<Self, String> { Err(UNAVAILABLE.into()) }
    pub fn exchange(&mut self, _: &[String], _: Duration,
                    _: impl FnMut(u16, &[String]) -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
        Err(UNAVAILABLE.into())
    }
}

#[cfg(unix)]
fn remaining(until: Instant) -> Result<Duration, String> {
    until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
        .ok_or_else(|| "время ответа JVM вышло".into())
}

#[cfg(unix)]
fn problem(error: io::Error) -> String {
    if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) {
        "время ответа JVM вышло".into()
    } else {
        format!("нет связи с JVM ({})", error.kind())
    }
}

#[cfg(unix)]
impl Wire {
    pub fn connect() -> Result<Self, String> {
        let path = std::env::var_os("MCSA_JVM_SOCKET").ok_or(UNAVAILABLE)?;
        let stream = UnixStream::connect(path).map_err(|_| UNAVAILABLE.to_owned())?;
        Ok(Self { stream })
    }

    fn send(&mut self, fields: &[String], until: Instant) -> Result<(), String> {
        let buffer = encode(fields)?;
        let mut bytes = buffer.as_slice();
        while !bytes.is_empty() {
            self.stream.set_write_timeout(Some(remaining(until)?)).map_err(problem)?;
            let n = self.stream.write(bytes).map_err(problem)?;
            if n == 0 { return Err(BAD.into()); }
            bytes = &bytes[n..];
        }
        Ok(())
    }

    fn read_all(&mut self, mut bytes: &mut [u8], until: Instant) -> Result<(), String> {
        while !bytes.is_empty() {
            self.stream.set_read_timeout(Some(remaining(until)?)).map_err(problem)?;
            let n = self.stream.read(bytes).map_err(problem)?;
            if n == 0 { return Err("JVM закрыла соединение с плагином".into()); }
            bytes = &mut bytes[n..];
        }
        Ok(())
    }

    fn receive(&mut self, until: Instant, left: &mut usize) -> Result<Vec<String>, String> {
        let mut len = [0; 4];
        self.read_all(&mut len, until)?;
        let size = u32::from_be_bytes(len) as usize;
        if !(4..=FRAME).contains(&size) || size > *left { return Err(BAD.into()); }
        *left -= size;
        let mut buffer = vec![0; size];
        self.read_all(&mut buffer, until)?;
        decode(&buffer)
    }

    pub fn exchange(&mut self, fields: &[String], timeout: Duration,
                    mut host: impl FnMut(u16, &[String]) -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
        let until = Instant::now() + timeout;
        let mut left = 16 * FRAME;
        self.send(fields, until)?;
        for _ in 0..=4096 {
            let frame = self.receive(until, &mut left)?;
            match frame[0].as_str() {
                "ok" => return Ok(frame.into_iter().skip(1).collect()),
                "err" if frame.len() == 2 => return Err(format!("JVM — {}", super::super::clean(&frame[1]))),
                "call" if frame.len() >= 2 => {
                    let op = frame[1].parse().map_err(|_| BAD)?;
                    let answer = match host(op, &frame[2..]) {
                        Ok(values) => std::iter::once("ok".into()).chain(values).collect(),
                        Err(error) => vec!["err".into(), error],
                    };
                    self.send(&answer, until)?;
                }
                _ => return Err(BAD.into()),
            }
        }
        Err("слишком много обращений к ядру за один вызов JVM".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_rejects_bad_sizes_utf8_and_trailing_bytes() {
        let fields = vec!["ok".into(), "".into(), "Привет 🌎".into(), "a\0b".into()];
        let frame = encode(&fields).unwrap();
        assert_eq!(decode(&frame[4..]).unwrap(), fields);
        assert_eq!(frame.len() - 4, u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize);
        for len in 4..frame.len() { assert!(decode(&frame[4..len]).is_err()); }
        let mut extra = frame[4..].to_vec();
        extra.push(0);
        assert!(decode(&extra).is_err());
        assert!(decode(&[0; 4]).is_err());
        assert!(decode(&[0,0,0,1,0,0,0,1,255]).is_err());
        assert!(decode(&[0,0,0,1,255,255,255,255]).is_err());
        assert!(encode(&[]).is_err());
        assert!(encode(&["x".repeat(FIELD + 1)]).is_err());
        assert!(encode(&vec!["x".repeat(FIELD); 4]).is_err());
        assert!(encode(&vec![String::new(); COUNT + 1]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn exchange_answers_nested_calls_in_order_and_rejects_oversized_input() {
        let (client, server) = UnixStream::pair().unwrap();
        let mut client = Wire { stream: client };
        let mut server = Wire { stream: server };
        let thread = std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(3);
            let mut left = FRAME;
            assert_eq!(server.receive(end, &mut left).unwrap(), ["run"]);
            server.send(&["call".into(), "60".into()], end).unwrap();
            assert_eq!(server.receive(end, &mut left).unwrap(), ["ok", "125"]);
            server.send(&["call".into(), "888".into()], end).unwrap();
            assert_eq!(server.receive(end, &mut left).unwrap(), ["err", "нет"]);
            server.send(&["ok".into(), "готово".into()], end).unwrap();
            assert_eq!(server.receive(end, &mut left).unwrap(), ["end"]);
            server.stream.write_all(&u32::MAX.to_be_bytes()).unwrap();
        });
        let result = client.exchange(&["run".into()], Duration::from_secs(3), |op, args| {
            assert!(args.is_empty());
            if op == 60 { Ok(vec!["125".into()]) } else { Err("нет".into()) }
        });
        assert_eq!(result.unwrap(), ["готово"]);
        assert!(client.exchange(&["end".into()], Duration::from_secs(3), |_, _| unreachable!()).is_err());
        thread.join().unwrap();
    }
}

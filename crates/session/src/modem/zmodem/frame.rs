use anyhow::{Result, bail, ensure};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const DLE: u8 = 0x18;
pub(super) const END: u8 = b'h';
pub(super) const MORE: u8 = b'i';
pub(super) const QUERY: u8 = b'j';
pub(super) const WAIT: u8 = b'k';

fn crc(data: &[u8]) -> [u8; 2] {
    let mut value = 0u16;
    for &byte in data {
        value ^= u16::from(byte) << 8;
        for _ in 0..8 {
            value = if value & 0x8000 != 0 {
                (value << 1) ^ 0x1021
            } else {
                value << 1
            };
        }
    }
    value.to_be_bytes()
}

fn escape(buf: &mut Vec<u8>, bytes: &[u8]) {
    for &b in bytes {
        if b & 0x60 == 0 {
            buf.extend_from_slice(&[DLE, b ^ 0x40]);
        } else {
            buf.push(b);
        }
    }
}

pub(super) fn hex(kind: u8, arg: u32) -> Vec<u8> {
    let mut bytes = vec![kind];
    bytes.extend_from_slice(&arg.to_le_bytes());
    bytes.extend_from_slice(&crc(&bytes));
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut frame = b"**\x18B".to_vec();
    for b in bytes {
        frame.extend_from_slice(&[DIGITS[usize::from(b >> 4)], DIGITS[usize::from(b & 15)]]);
    }
    frame.extend_from_slice(b"\r\x8a");
    if !matches!(kind, 3 | 8) {
        frame.push(0x11);
    }
    frame
}

pub(super) fn header(kind: u8, arg: u32) -> Vec<u8> {
    let mut bytes = vec![kind];
    bytes.extend_from_slice(&arg.to_le_bytes());
    bytes.extend_from_slice(&crc(&bytes));
    let mut frame = b"*\x18A".to_vec();
    escape(&mut frame, &bytes);
    frame
}

pub(super) fn append(frame: &mut Vec<u8>, data: &[u8], end: u8) {
    escape(frame, data);
    frame.extend_from_slice(&[DLE, end]);
    let mut input = data.to_vec();
    input.push(end);
    escape(frame, &crc(&input));
}

async fn next(input: &mut (impl AsyncRead + Unpin)) -> Result<u8> {
    for _ in 0..128 {
        let b = input.read_u8().await?;
        if !matches!(b, 0x11 | 0x13 | 0x91 | 0x93) {
            return Ok(b);
        }
    }
    bail!("Excess control bytes")
}

async fn unescape(input: &mut (impl AsyncRead + Unpin)) -> Result<(u8, bool)> {
    let b = next(input).await?;
    if b != DLE {
        return Ok((b, false));
    }
    let code = next(input).await?;
    match code {
        END..=WAIT => Ok((code, true)),
        b'l' => Ok((127, false)),
        b'm' => Ok((255, false)),
        v if v & 0x60 == 0x40 => Ok((v ^ 0x40, false)),
        _ => bail!("Invalid ZDLE escape"),
    }
}

async fn value(input: &mut (impl AsyncRead + Unpin)) -> Result<u8> {
    let (b, end) = unescape(input).await?;
    ensure!(!end, "Early packet end");
    Ok(b)
}

pub(super) async fn read(input: &mut (impl AsyncRead + Unpin)) -> Result<(u8, u32)> {
    let mut pads = 0;
    for _ in 0..4096 {
        match next(input).await? {
            b'*' => pads += 1,
            DLE if pads > 0 => {
                let mut h = [0; 7];
                match next(input).await? {
                    b'B' => {
                        for b in &mut h {
                            let a = char::from(input.read_u8().await?).to_digit(16);
                            let z = char::from(input.read_u8().await?).to_digit(16);
                            let (Some(a), Some(z)) = (a, z) else {
                                bail!("Invalid hex")
                            };
                            *b = (a * 16 + z) as u8;
                        }
                        let mut eol = input.read_u8().await? & 0x7f;
                        if eol == 13 {
                            eol = input.read_u8().await? & 0x7f;
                        }
                        ensure!(eol == 10, "Invalid line ending");
                    }
                    b'A' => {
                        for b in &mut h {
                            *b = value(input).await?;
                        }
                    }
                    _ => bail!("Unsupported header"),
                }
                ensure!(crc(&h[..5]) == h[5..], "Corrupt header");
                return Ok((h[0], u32::from_le_bytes([h[1], h[2], h[3], h[4]])));
            }
            _ => pads = 0,
        }
    }
    bail!("Header missing")
}

pub(super) async fn packet(input: &mut (impl AsyncRead + Unpin)) -> Result<(Vec<u8>, u8)> {
    let mut data = Vec::with_capacity(1025);
    while data.len() <= 8192 {
        let (b, end) = unescape(input).await?;
        data.push(b);
        if end {
            let check = [value(input).await?, value(input).await?];
            ensure!(crc(&data) == check, "Corrupt data");
            data.pop();
            return Ok((data, b));
        }
    }
    bail!("Packet too long")
}

pub(super) async fn reply(out: &mut (impl AsyncWrite + Unpin), kind: u8, arg: u32) -> Result<()> {
    out.write_all(&hex(kind, arg)).await?;
    Ok(())
}

#[test]
fn crc16_matches_xmodem_vector() {
    assert_eq!(crc(b"123456789"), [0x31, 0xc3]);
    assert_eq!(hex(0, 0), b"**\x18B00000000000000\r\x8a\x11");
}

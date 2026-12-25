use hmac::{Hmac, Mac};
use scad_core::{Checked, Outcome, Verdict};
use serde_json::Value;
use sha2::Sha256;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::{env, fs, fs::OpenOptions};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

type ReceiptMac = Hmac<Sha256>;

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 1,
    degraded: None,
    usage: 1,
    extra: &[],
};

/// Old single-part runs could replace source hashes in a full validation receipt.
pub fn assembly_refresh_required(record: &Value) -> bool {
    record["mode"] == "--all"
        && (record["assembly_refresh_required"] == true
            || (record["last_single"].is_object() && !record["last_single"]["sources"].is_object()))
}

fn key_path() -> io::Result<PathBuf> {
    let home = || {
        env::home_dir().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "cannot locate the receipt key without a user home directory",
            )
        })
    };
    let configured = env::var_os("SCAD_RECEIPT_KEY")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    match configured {
        Some(path) if path.starts_with("~") => {
            Ok(home()?.join(path.strip_prefix("~").map_err(io::Error::other)?))
        }
        Some(path) => Ok(path),
        None => Ok(home()?.join(".config/scad-modeler/receipt.key")),
    }
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        result.push(char::from(HEX[usize::from(byte >> 4)]));
        result.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    result
}

fn decode_mac(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let from_hex = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let mut output = [0; 32];
    for (out, digits) in output.iter_mut().zip(s.as_bytes().as_chunks::<2>().0) {
        *out = (from_hex(digits[0])? << 4) | from_hex(digits[1])?;
    }
    Some(output)
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn replace_from_temp(path: &Path, contents: &[u8], key: bool) -> io::Result<()> {
    let mut suffix = [0; 16];
    getrandom::fill(&mut suffix).map_err(|error| io::Error::other(error.to_string()))?;
    let temp = parent(path).join(format!(".scad-receipt-{}", hex(&suffix)));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(if key { 0o600 } else { 0o666 });
    let mut file = options.open(&temp)?;
    let result = (|| {
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        if key {
            // Publish the fully written key atomically without replacing one
            // created by another validator while this process was starting.
            match fs::hard_link(&temp, path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
                result => result,
            }
        } else {
            fs::rename(&temp, path)
        }
    })();
    let _ = fs::remove_file(temp);
    result
}

fn key_bytes(path: &Path, create: bool) -> io::Result<Vec<u8>> {
    let contents = match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound && create => {
            fs::create_dir_all(parent(path))?;
            let mut secret = [0; 32];
            getrandom::fill(&mut secret).map_err(|error| io::Error::other(error.to_string()))?;
            replace_from_temp(path, hex(&secret).as_bytes(), true)?;
            fs::read(path)?
        }
        result => result?,
    };
    let space = |byte: u8| matches!(byte, b'\t'..=b'\r' | b' ');
    let start = contents
        .iter()
        .position(|&byte| !space(byte))
        .unwrap_or(contents.len());
    let end = contents
        .iter()
        .rposition(|&byte| !space(byte))
        .map_or(start, |offset| offset + 1);
    Ok(contents[start..end].to_vec())
}

fn json_string(value: &str, output: &mut String) {
    output.push('"');
    for symbol in value.chars() {
        let escape = match symbol {
            '"' => r#"\""#,
            '\\' => r"\\",
            '\u{08}' => r"\b",
            '\t' => r"\t",
            '\n' => r"\n",
            '\u{0c}' => r"\f",
            '\r' => r"\r",
            '\u{20}'..='\u{7e}' => {
                output.push(symbol);
                continue;
            }
            _ => {
                let mut units = [0; 2];
                for &mut unit in symbol.encode_utf16(&mut units) {
                    output.push_str(&format!("\\u{unit:04x}"));
                }
                continue;
            }
        };
        output.push_str(escape);
    }
    output.push('"');
}

#[allow(clippy::cast_possible_truncation)]
fn json_number(number: &serde_json::Number, output: &mut String) {
    let spelling = number.to_string();
    if !spelling.contains(['.', 'e', 'E']) {
        output.push_str(if spelling == "-0" { "0" } else { &spelling });
        return;
    }
    let Ok(value) = spelling.parse::<f64>() else {
        output.push_str(&spelling);
        return;
    };
    if value.is_sign_negative() {
        output.push('-');
    }
    if value == 0.0 {
        output.push_str("0.0");
        return;
    }
    if value.is_infinite() {
        output.push_str("Infinity");
        return;
    }
    let shortest = value.abs().to_string();
    let (mantissa, exponent) = shortest
        .split_once(['e', 'E'])
        .map_or((shortest.as_str(), 0), |(m, e)| {
            (m, e.parse::<i32>().unwrap_or_default())
        });
    let decimal = mantissa.find('.').unwrap_or(mantissa.len()) as i32;
    let digits: String = mantissa.chars().filter(|&symbol| symbol != '.').collect();
    let front = digits.len() - digits.trim_start_matches('0').len();
    let trimmed = digits[front..].trim_end_matches('0');
    let exponent = exponent + decimal - front as i32 - 1;
    if !(-4..16).contains(&exponent) {
        output.push_str(&trimmed[..1]);
        if trimmed.len() > 1 {
            output.push('.');
            output.push_str(&trimmed[1..]);
        }
        output.push_str(&format!("e{exponent:+03}"));
    } else {
        let decimal = exponent + 1;
        if decimal <= 0 {
            output.push_str("0.");
            output.extend(std::iter::repeat_n('0', (-decimal) as usize));
            output.push_str(trimmed);
        } else {
            let decimal = decimal as usize;
            if decimal >= trimmed.len() {
                output.push_str(trimmed);
                output.extend(std::iter::repeat_n('0', decimal - trimmed.len()));
                output.push_str(".0");
            } else {
                output.push_str(&trimmed[..decimal]);
                output.push('.');
                output.push_str(&trimmed[decimal..]);
            }
        }
    }
}

fn json_value(value: &Value, out: &mut String, sort_keys: bool) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Number(number) => json_number(number, out),
        Value::String(value) => json_string(value, out),
        Value::Array(values) => {
            out.push('[');
            for (index, item) in values.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                json_value(item, out, sort_keys);
            }
            out.push(']');
        }
        Value::Object(object) => {
            let mut entries: Vec<_> = object.iter().collect();
            if sort_keys {
                entries.sort_unstable_by_key(|(name, _)| *name);
            }
            out.push('{');
            for (index, (name, value)) in entries.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                json_string(name, out);
                out.push(':');
                json_value(value, out, sort_keys);
            }
            out.push('}');
        }
    }
}

fn mac(rec: &Value, key: &[u8]) -> Option<ReceiptMac> {
    let mut unsigned = rec.clone();
    unsigned.as_object_mut()?.shift_remove("hmac");
    let mut message = String::new();
    json_value(&unsigned, &mut message, true);
    let mut mac = ReceiptMac::new_from_slice(key).ok()?;
    mac.update(message.as_bytes());
    Some(mac)
}

/// Attach the configured receipt-key MAC to an in-memory cache record.
pub fn sign_value(rec: &mut Value, create_key: bool) -> bool {
    let Ok(key) = key_path().and_then(|path| key_bytes(&path, create_key)) else {
        return false;
    };
    let Some(tag) = mac(rec, &key) else {
        return false;
    };
    rec["hmac"] = Value::String(hex(&tag.finalize().into_bytes()));
    true
}

/// Verify an in-memory cache record without creating a key.
pub fn verify_value(rec: &Value) -> bool {
    let Some(tag) = rec.get("hmac").and_then(Value::as_str).and_then(decode_mac) else {
        return false;
    };
    let Ok(key) = key_path().and_then(|path| key_bytes(&path, false)) else {
        return false;
    };
    mac(rec, &key).is_some_and(|mac| mac.verify_slice(&tag).is_ok())
}

/// Verify a parsed receipt against the configured machine key.
pub fn verify(rec: &Value) -> bool {
    let Some(tag) = rec.get("hmac").and_then(Value::as_str).and_then(decode_mac) else {
        return false;
    };
    let Ok(key) = key_path().and_then(|path| key_bytes(&path, false)) else {
        return false;
    };
    mac(rec, &key).is_some_and(|mac| mac.verify_slice(&tag).is_ok())
}

pub fn sign(path: &Path) -> io::Result<()> {
    let mut rec = parse(path)?;
    if !rec.is_object() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected a receipt object",
        ));
    }
    let key = key_bytes(&key_path()?, true)?;
    let tag =
        mac(&rec, &key).ok_or_else(|| io::Error::other("could not initialize receipt HMAC"))?;
    rec["hmac"] = Value::String(hex(&tag.finalize().into_bytes()));
    let mut serialized = String::new();
    json_value(&rec, &mut serialized, false);
    replace_from_temp(path, serialized.as_bytes(), false)
}

fn parse(path: &Path) -> io::Result<Value> {
    serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
}

pub fn run(action: &str, path: &Path) -> Outcome {
    let result = match action {
        "sign" => sign(path).map(|()| true),
        "verify" => parse(path).map(|rec| verify(&rec)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected receipt-sign sign or verify",
        )),
    };
    match result {
        Ok(true) if action == "sign" => Outcome::new(Verdict::Done, vec![]),
        Ok(true) => Outcome::new(verified_signature_verdict(), vec![]),
        Ok(false) => Outcome::new(Verdict::Fail, vec![]),
        Err(error) => {
            let diagnostic = format!("{}: {error}", path.display());
            Outcome::new(Verdict::Usage(diagnostic.clone()), vec![])
                .with_stderr(vec![format!("ERROR: {diagnostic}")])
        }
    }
}

fn verified_signature_verdict() -> Verdict {
    Checked::new(1).map_or(Verdict::Done, Verdict::Passed)
}

#[cfg(test)]
mod tests {
    use super::run;
    use scad_core::{Checked, Verdict};
    use std::{env, fs, process::Command};

    #[test]
    fn verified_receipt_counts_its_signature() {
        let dir = env::temp_dir().join(format!("receipt-sign-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let key = dir.join("receipt.key");
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "receipt_sign::tests::receipt_sign_roundtrip_child",
                "--nocapture",
            ])
            .env("SCAD_RECEIPT_KEY", &key)
            .env("SCAD_RECEIPT_TEST_DIR", &dir)
            .status()
            .unwrap();
        assert!(status.success());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn receipt_sign_roundtrip_child() {
        let Some(dir) = env::var_os("SCAD_RECEIPT_TEST_DIR").map(std::path::PathBuf::from) else {
            return;
        };
        let receipt = dir.join("receipt.json");
        fs::write(&receipt, br#"{"mode":"test"}"#).unwrap();
        assert_eq!(run("sign", &receipt).verdict, Verdict::Done);
        assert_eq!(
            run("verify", &receipt).verdict,
            Verdict::Passed(Checked::new(1).unwrap())
        );

        fs::write(&receipt, br#"{"mode":"tampered","hmac":"0000000000000000000000000000000000000000000000000000000000000000"}"#).unwrap();
        assert_eq!(run("verify", &receipt).verdict, Verdict::Fail);
    }
}

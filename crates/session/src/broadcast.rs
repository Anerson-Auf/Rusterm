use crate::{Session, input::InputSender};
use rusterm_i18n as tr;

pub const MAX_TARGETS: usize = 32;

/// One line to send to a reviewed set of existing SSH shells.
pub struct Command(String);

impl Command {
    pub fn parse(line: &str) -> Result<Self, &'static str> {
        if line.len()>4096 || line.trim().is_empty() || line.chars().any(|c|c.is_control() ||
            matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')){
            return Err(tr::broadcast_invalid());
        }
        Ok(Self(line.to_owned()))
    }

    pub fn line(&self) -> &str {
        &self.0
    }

    /// Admission is all or none. A network disconnect can still interrupt delivery.
    pub fn enqueue(&self, targets: &[&Session]) -> Result<(), &'static str> {
        if !(1..=MAX_TARGETS).contains(&targets.len()) {
            return Err(tr::broadcast_select());
        }
        let mut senders = Vec::with_capacity(targets.len());
        for session in targets {
            let Some(link) = session.forwarding.shell() else {
                return Err(tr::broadcast_changed());
            };
            if !link.ssh.upgrade().is_some_and(|s| s.is_connected()) {
                return Err(tr::broadcast_changed());
            }
            senders.push(&session.input);
        }
        let mut line = self.0.as_bytes().to_vec();
        line.push(b'\r');
        InputSender::enqueue_all(&senders, &line).map_err(|_| tr::broadcast_changed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_printable_line_only() {
        for value in [
            "", "  ", "a\nb", "a\r", "\u{202e}", "a\t", "\u{1b}", "x\u{85}", "\u{2067}",
        ] {
            assert!(Command::parse(value).is_err());
        }
        assert!(Command::parse(&"я".repeat(2049)).is_err());
        let command = Command::parse("  echo Привет!").unwrap();
        assert_eq!(command.line(), "  echo Привет!");
        assert!(command.enqueue(&[]).is_err());
        assert!(command.enqueue(&[&Session::dormant()]).is_err());
    }
}

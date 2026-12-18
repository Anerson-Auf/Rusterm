use crate::{SshError, handler::SshHandler};
use russh::client::{Handle, KeyboardInteractiveAuthResponse as Response, Prompt};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

const MAX_ROUNDS: usize = 8;
const MAX_PROMPTS: usize = 8;

pub struct Challenge {
    name: String,
    instructions: String,
    prompts: Vec<Prompt>,
    reply: oneshot::Sender<Zeroizing<Vec<String>>>,
}

fn printable(text: &str, max: usize, multiline: bool) -> bool {
    text.len() <= max && text.chars().all(|c| {
        if multiline && matches!(c, '\n' | '\r' | '\t') {
            return true;
        }
        !c.is_control() && !matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
}

impl Challenge {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn instructions(&self) -> &str {
        &self.instructions
    }
    pub fn prompts(&self) -> &[Prompt] {
        &self.prompts
    }

    fn validate(&self) -> Result<(), SshError> {
        if !printable(&self.name, 256, false)
            || !printable(&self.instructions, 4096, true)
            || self.prompts.len() > MAX_PROMPTS
            || self
                .prompts
                .iter()
                .any(|p| p.prompt.trim().is_empty() || !printable(&p.prompt, 512, false))
        {
            return Err(SshError::InvalidChallenge);
        }
        Ok(())
    }

    /// Consuming the exchange prevents resubmission into a later round.
    pub fn respond(self, answers: Vec<String>) -> Result<(), SshError> {
        let answers = Zeroizing::new(answers);
        if answers.len() != self.prompts.len()
            || answers
                .iter()
                .any(|a| a.len() > 4096 || a.chars().any(char::is_control))
        {
            return Err(SshError::InvalidChallenge);
        }
        self.reply.send(answers).map_err(|_| SshError::Disconnected)
    }
}

pub(crate) async fn exchange(
    handle: &mut Handle<SshHandler>,
    username: &str,
    ask: &(dyn Fn(Challenge) -> bool + Sync),
) -> Result<(), SshError> {
    let mut result = handle
        .authenticate_keyboard_interactive_start(username, None)
        .await
        .map_err(SshError::AuthenticationFailed)?;
    for round in 0..=MAX_ROUNDS {
        match result {
            Response::Success => return Ok(()),
            Response::Failure { .. } => return Err(SshError::AuthenticationRejected),
            Response::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                if round == MAX_ROUNDS {
                    return Err(SshError::InvalidChallenge);
                }
                let (reply, responses) = oneshot::channel();
                let challenge = Challenge {
                    name,
                    instructions,
                    prompts,
                    reply,
                };
                challenge.validate()?;
                if !ask(challenge) {
                    return Err(SshError::AuthenticationRejected);
                }
                let mut answers = responses
                    .await
                    .map_err(|_| SshError::AuthenticationRejected)?;
                result = handle
                    .authenticate_keyboard_interactive_respond(std::mem::take(&mut *answers))
                    .await
                    .map_err(SshError::AuthenticationFailed)?;
            }
        }
    }
    Err(SshError::InvalidChallenge)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(prompt: &str, count: usize) -> Challenge {
        Challenge {
            name: "Login".into(),
            instructions: "Read this\r\nthen continue".into(),
            prompts: (0..count)
                .map(|_| Prompt {
                    prompt: prompt.into(),
                    echo: false,
                })
                .collect(),
            reply: oneshot::channel().0,
        }
    }

    #[test]
    fn rejects_controls_bidi_and_excessive_server_text() {
        assert!(request("Код", 8).validate().is_ok());
        assert!(request("", 0).validate().is_ok());
        for prompt in [
            "\u{202e}ode",
            "  ",
            "x\x1b[2J",
            "one\ntwo",
            &"x".repeat(513),
        ] {
            assert!(request(prompt, 1).validate().is_err());
        }
        assert!(request("Code", 9).validate().is_err());
        let mut bad = request("Code", 1);
        bad.instructions = "x".repeat(4097);
        assert!(bad.validate().is_err());
        bad.instructions.clear();
        bad.name = "\x1b[m".into();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn rejects_mismatched_and_late_answers() {
        for answers in [vec![], vec!["x\n".into()], vec!["x".repeat(4097)]] {
            assert!(matches!(
                request("Code", 1).respond(answers),
                Err(SshError::InvalidChallenge)
            ));
        }
        assert!(matches!(
            request("Code", 1).respond(vec!["ok".into()]),
            Err(SshError::Disconnected)
        ));
    }
}

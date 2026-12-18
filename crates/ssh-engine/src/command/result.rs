use std::borrow::Cow;

use crate::{errors::SshError, output::OutputError};

/// Describes how the remote process exited.
#[derive(Debug)]
pub enum CommandExit {
    Status(u32),
    Signal {
        signal: String,
        core_dumped: bool,
        error_message: String,
    },
}

/// Describes why command processing stopped.
#[derive(Debug)]
pub enum CommandTermination {
    Completed,
    Cancelled,
    OutputLimitExceeded,
    OutputFailed(OutputError),
    ChannelClosedUnexpectedly,
    CommandRejected,
}

/// Contains command execution and finalization metadata.
#[derive(Debug)]
pub struct CommandCompletion {
    pub exit: Option<CommandExit>,
    pub termination: CommandTermination,
    pub close_error: Option<SshError>,
    pub flush_error: Option<OutputError>,
}

impl CommandCompletion {
    pub fn success(&self) -> bool {
        matches!(self.termination, CommandTermination::Completed)
            && matches!(self.exit, Some(CommandExit::Status(0)))
            && self.close_error.is_none()
            && self.flush_error.is_none()
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self.termination, CommandTermination::Cancelled)
    }

    pub fn exit_status(&self) -> Option<u32> {
        match &self.exit {
            Some(CommandExit::Status(status)) => Some(*status),
            _ => None,
        }
    }

    pub fn limit_exceeded(&self) -> bool {
        matches!(self.termination, CommandTermination::OutputLimitExceeded)
    }
}

/// Contains buffered command output and execution metadata.
#[derive(Debug)]
pub struct CommandOutput {
    pub output: Vec<u8>,
    pub err: Vec<u8>,
    pub completion: CommandCompletion,
}

impl CommandOutput {
    pub fn stdout_text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.output)
    }

    pub fn stderr_text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.err)
    }

    pub fn success(&self) -> bool {
        self.completion.success()
    }

    pub fn exit_status(&self) -> Option<u32> {
        self.completion.exit_status()
    }

    pub fn output_size(&self) -> usize {
        self.output.len() + self.err.len()
    }
}

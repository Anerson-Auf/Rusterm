use super::ProfileWriter;
use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use rusterm_i18n as tr;
use std::sync::Arc;

const MAX_ROWS: usize = 5000;
const MAX_SIZE: usize = 8 * 1024 * 1024;
const MAX_PARAMETERS: usize = 12;
const MAX_COMMAND: usize = 16384;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub name: String,
    pub group: String,
    pub body: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Version {
    pub id: i64,
    revision: i64,
}

pub struct Snippet {
    pub version: Version,
    pub draft: Draft,
    search: String,
}

impl Snippet {
    pub fn matches(&self, query: &str) -> bool {
        query
            .split_whitespace()
            .all(|word| self.search.contains(word))
    }
}

pub enum Change {
    Load,
    Write(Option<Version>, Draft),
    Remove(Version),
}

pub type Snapshot = Arc<[Snippet]>;

fn allowed(c: char) -> bool {
    !c.is_control()
        && !matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
}

impl Draft {
    pub(super) fn normalized(mut self) -> Result<Self> {
        self.name = self.name.trim().to_owned();
        self.group = self.group.trim().to_owned();
        self.body = self
            .body
            .replace("\r\n", "\n")
            .trim_end_matches('\n')
            .to_owned();
        ensure!(
            !self.name.is_empty()
                && self.name.len() <= 256
                && self.group.len() <= 256
                && self.name.chars().chain(self.group.chars()).all(allowed)
                && !self.body.trim().is_empty()
                && self.body.len() <= MAX_COMMAND
                && self.body.chars().all(|c| c == '\n' || allowed(c)),
            tr::snippet_invalid()
        );
        self.parameters()?;
        Ok(self)
    }

    pub fn parameters(&self) -> Result<Vec<&str>> {
        let mut keys = vec![];
        let mut rest = self.body.as_str();
        while let Some((_, tail)) = rest.split_once("{{") {
            let (key, after) = tail
                .split_once("}}")
                .ok_or_else(|| anyhow::anyhow!(tr::snippet_syntax()))?;
            ensure!(
                !key.is_empty()
                    && key.len() <= 48
                    && key.chars().all(|c| c.is_alphanumeric() || c == '_'),
                tr::snippet_syntax()
            );
            if !keys.contains(&key) {
                ensure!(keys.len() < MAX_PARAMETERS, tr::snippet_syntax());
                keys.push(key);
            }
            rest = after;
        }
        Ok(keys)
    }

    /// Accept individual words only. The caller still previews the complete text.
    pub fn expand(&self, values: &[String]) -> Result<String> {
        let names = self.parameters()?;
        ensure!(values.len() == names.len(), tr::snippet_value());
        let mut out = self.body.clone();
        for (name, value) in names.into_iter().zip(values) {
            ensure!(
                !value.is_empty()
                    && value.len() <= 256
                    && value
                        .chars()
                        .all(|c| c.is_alphanumeric() || "_.-:/@+".contains(c)),
                tr::snippet_value()
            );
            let token = format!("{{{{{name}}}}}");
            let growth = value.len().saturating_sub(token.len()) * out.matches(&token).count();
            ensure!(out.len() + growth <= MAX_COMMAND, tr::snippet_invalid());
            out = out.replace(&token, value);
        }
        Ok(out)
    }
}

pub(super) fn read(db: &Connection) -> Result<Snapshot> {
    let mut statement=db.prepare("SELECT id, revision, name, category, body FROM snippets ORDER BY category COLLATE NOCASE,name COLLATE NOCASE,id")?;
    let mut rows = statement.query([])?;
    let mut items = vec![];
    let mut size = 0;
    while let Some(row) = rows.next()? {
        let version = Version {
            id: row.get(0)?,
            revision: row.get(1)?,
        };
        let draft = Draft {
            name: row.get(2)?,
            group: row.get(3)?,
            body: row.get(4)?,
        }
        .normalized()?;
        size += draft.name.len() + draft.group.len() + draft.body.len();
        ensure!(
            items.len() < MAX_ROWS && size <= MAX_SIZE,
            tr::snippet_limit()
        );
        let search = format!("{} {} {}", draft.group, draft.name, draft.body).to_lowercase();
        items.push(Snippet {
            version,
            draft,
            search,
        });
    }
    Ok(items.into())
}

impl ProfileWriter {
    pub fn snippets(&mut self, change: Change) -> Result<Snapshot> {
        if matches!(change, Change::Load) {
            return read(&self.db);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        write(&tx, change)?;
        let entries = read(&tx)?;
        tx.commit()?;
        Ok(entries)
    }
}

pub(super) fn write(tx: &Connection, change: Change) -> Result<()> {
    let changed = match change {
        Change::Load => anyhow::bail!(tr::snippet_invalid()),
        Change::Write(id, draft) => {
            let draft = draft.normalized()?;
            if let Some(version) = id {
                tx.execute("UPDATE snippets SET name=?1, category=?2, body=?3, revision=revision+1 WHERE id=?4 AND revision=?5",
                        params![draft.name,draft.group,draft.body,version.id,version.revision])?
            } else {
                tx.execute(
                    "INSERT INTO snippets(name,category,body) VALUES(?1,?2,?3)",
                    params![draft.name, draft.group, draft.body],
                )?
            }
        }
        Change::Remove(version) => tx.execute(
            "DELETE FROM snippets WHERE id=?1 AND revision=?2",
            (version.id, version.revision),
        )?,
    };
    ensure!(changed == 1, tr::snippet_stale());
    Ok(())
}

#[cfg(test)]
mod tests;

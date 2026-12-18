use super::*;
use crate::Profiles;

fn draft(body: &str) -> Draft {
    Draft {
        name: "  Статус  ".into(),
        group: " API ".into(),
        body: body.into(),
    }
}

#[test]
fn expand_parameters_in_first_appearance_order() -> Result<()> {
    let form = draft("status {{сервис}}\r\nshow {{node_2}} {{сервис}}\n").normalized()?;
    assert_eq!(form.parameters()?, ["сервис", "node_2"]);
    assert_eq!(
        form.expand(&["сервер-1".into(), "api.example:4400".into()])?,
        "status сервер-1\nshow api.example:4400 сервер-1"
    );
    assert!(form.expand(&[]).is_err());
    for name in [
        "",
        "two words",
        "\r",
        "\n",
        "$var",
        "x;y",
        "a|b",
        "$(date)",
        "\u{2069}",
        "{{node_2}}",
    ] {
        assert!(form.expand(&[name.into(), "web".into()]).is_err());
    }
    let long = draft(&"{{node}}".repeat(300)).normalized()?;
    assert!(long.expand(&["a".repeat(128)]).is_err());
    Ok(())
}

#[test]
fn invalid_text_and_unbounded_templates_are_rejected() {
    for s in [
        "\r\n",
        "a\u{7f}",
        "\u{009b}",
        "x\rctrl",
        "\x1b[201~",
        "a\u{202e}",
        "{{x",
        "{{}}",
        "{{a b}}",
        "{{1{{2}}",
    ] {
        assert!(draft(s).normalized().is_err());
    }
    let too_many = (0..=MAX_PARAMETERS)
        .map(|i| format!("{{{{n{i}}}}}"))
        .collect::<String>();
    assert!(draft(&too_many).normalized().is_err());
    assert!(draft(&"z".repeat(MAX_COMMAND + 1)).normalized().is_err());
}

#[test]
fn reload_search_and_reject_stale_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let open = || -> Result<ProfileWriter> {
        Ok(Profiles::open_with_store(dir.path(), None)?.writer.unwrap())
    };
    let mut a = open()?;
    let mut b = open()?;
    let original = a.snippets(Change::Write(None, draft("show {{host}}")))?;
    let v = original[0].version;
    assert_eq!(original[0].draft.group, "API");
    assert!(original[0].matches("статус api host"));
    assert!(!original[0].matches("api other"));
    original[0].draft.expand(&["example.local".into()])?;
    assert_eq!(b.snippets(Change::Load)?[0].draft.body, "show {{host}}");
    let new = b.snippets(Change::Write(Some(v), draft("new")))?[0].version;
    assert!(
        a.snippets(Change::Write(Some(v), draft("overwrite")))
            .is_err()
    );
    assert!(a.snippets(Change::Remove(v)).is_err());
    assert_eq!(open()?.snippets(Change::Load)?[0].draft.body, "new");
    assert!(b.snippets(Change::Remove(new))?.is_empty());
    let replaced = b.snippets(Change::Write(None, draft("another")))?;
    assert_ne!(replaced[0].version.id, v.id);
    assert!(a.snippets(Change::Remove(v)).is_err());
    Ok(())
}

#[test]
fn over_limit_rolls_back_without_removing_existing_rows() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut writer = Profiles::open_with_store(dir.path(), None)?.writer.unwrap();
    writer.db.execute(
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<?1)
        INSERT INTO snippets(name, category, body) SELECT n, 'test', 'pwd' FROM seq",
        [MAX_ROWS as i64],
    )?;
    assert!(writer.snippets(Change::Write(None, draft("new"))).is_err());
    assert_eq!(writer.snippets(Change::Load)?.len(), MAX_ROWS);
    Ok(())
}

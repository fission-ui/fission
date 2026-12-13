use fission::terminal::TerminalApp;

// A terminal key changes the same Quote that our desktop buttons edited.
fn edit(state: &mut Quote, key: &KeyCode, modifiers: u8) -> bool {
    if modifiers != 0 {
        return false;
    }
    match key {
        KeyCode::Up if state.pages < 99 => state.pages += 1,
        KeyCode::Down if state.pages > 1 => state.pages -= 1,
        KeyCode::Right if state.screens < 99 => state.screens += 1,
        KeyCode::Left if state.screens > 1 => state.screens -= 1,
        KeyCode::Char('r') => *state = Quote::default(),
        _ => return false,
    }
    true
}

fission_component! {
    pub TerminalQuote<Quote>
    view(_quote, state, cx) {} => Column(
        children: [
            Text(cx.view.tr("quote.title")),
            Text(cx.view.tr("quote.base")),
            Text(format!("{}: {}", cx.view.tr("quote.pages"), state.pages)),
            Text(format!("{}: {}", cx.view.tr("quote.screens"), state.screens)),
            Text(pounds(state.total())),
            Text(cx.view.tr("keys.pages")),
            Text(cx.view.tr("keys.screens")),
            Text(cx.view.tr("keys.reset")),
        ],
    )
}

fn calculator(quote: Quote) -> TerminalApp<Quote, TerminalQuote> {
    TerminalApp::new_with_global_state(TerminalQuote, quote)
        .with_env(crate::labels::environment("en-GB"))
        .with_key_handler(edit)
}

pub fn run() -> anyhow::Result<()> {
    calculator(Quote::default()).run()
}

#[test]
fn the_right_arrow_adds_a_screen() -> anyhow::Result<()> {
    let mut quote = Quote::default();
    assert!(edit(&mut quote, &KeyCode::Right, 0));
    assert_eq!((quote.pages, quote.screens), (4, 4));
    let frame = calculator(quote).render_frame(80, 24)?;
    assert!(
        frame.as_plain_text().contains("£1,100"),
        "{}",
        frame.as_plain_text()
    );
    Ok(())
}

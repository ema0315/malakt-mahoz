use crate::terminal_palette as palette;
use vt100::{capture::BasicFormattedCaptureRange, Parser, Screen};

fn transcript(screen: &Screen) -> String {
    let mut output = String::new();
    screen
        .write_contents_formatted_basic(
            &mut output,
            BasicFormattedCaptureRange::Full(&mut Default::default()),
        )
        .unwrap();
    output.truncate(output.trim_end_matches('\n').len());
    output
}

pub(crate) fn render(text: String) -> String {
    if !text.contains(['\r', '\x1b', '\x08']) {
        return text;
    }
    let normalized = text.replace("\r\n", "\n");
    if !normalized.contains(['\r', '\x08'])
        && normalized.split("\x1b[").skip(1).all(|s| {
            s.trim_start_matches(['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', ';', ':'])
                .starts_with('m')
        })
    {
        return text;
    }
    let mut parser = Parser::new(
        Parser::DEFAULT_ROWS,
        Parser::DEFAULT_COLS,
        palette::SCROLLBACK,
    );
    parser.process(normalized.replace('\n', "\r\n").as_bytes());
    transcript(parser.screen())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_repaint_in_place_and_clear_the_screen() {
        assert_eq!(render("0%\r1%".into()), "1%");
        assert_eq!(render("k7\x1b[2J\x1b[Hn4".into()), "n4");
        assert_eq!(render("k7\r\nn4\nx8\rq6".into()), "k7\nn4\nq6");
        assert_eq!(
            render("k7\n\x1b[31mn4\x1b[0m".into()),
            "k7\n\x1b[31mn4\x1b[0m"
        );
    }
}

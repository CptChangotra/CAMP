//! The colour of the robot and of a tick. It goes on after the layout is done, so widths stay true.

use std::io::IsTerminal;

pub const ORANGE: &str = "38;5;214";
pub const GREEN: &str = "38;5;78";
pub const DIM: &str = "2";

/// Only for a person's terminal, and not when `NO_COLOR` asks for none.
pub fn wanted() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    std::io::stdout().is_terminal()
        && !set("NO_COLOR")
        && std::env::var_os("TERM").is_none_or(|term| term != "dumb")
        // The old Windows console prints the codes instead of obeying them.
        && (!cfg!(windows) || set("WT_SESSION") || set("TERM"))
}

fn paint(text: &str, code: &str) -> String {
    format!("\x1b[{code}m{text}\x1b[0m")
}

/// Colour the tick of each finished session.
pub fn ticks(table: &str) -> String {
    table.replace("\n| ✓ ", &format!("\n| {} ", paint("✓", GREEN)))
}

/// Colour the robot, whose lines end lines of `text`, in order.
pub fn art(text: &str, art: &[String], code: &str) -> String {
    let mut art = art.iter().map(|l| l.trim_end()).peekable();
    let mut out = String::new();
    for line in text.lines() {
        match art
            .peek()
            .and_then(|part| Some((line.strip_suffix(part)?, *part)))
        {
            Some((before, part)) => {
                out += before;
                out += &paint(part, code);
                art.next();
            }
            None => out += line,
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_art_is_coloured() {
        assert_eq!(
            art("| a |  o\n |\n", &["o".into(), "|".into()], DIM),
            format!("| a |  {}\n {}\n", paint("o", DIM), paint("|", DIM))
        );
    }
}

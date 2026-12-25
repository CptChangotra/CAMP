//! Plain ASCII tables: readable in any terminal, over SSH and in logs.

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Right,
}

/// An empty row draws a separator line.
pub fn render(columns: &[(&str, Align)], rows: &[Vec<String>]) -> String {
    let width = |text: &str| text.chars().count();
    let widths: Vec<usize> = columns
        .iter()
        .enumerate()
        .map(|(i, (title, _))| {
            rows.iter()
                .filter_map(|r| r.get(i))
                .map(|cell| width(cell))
                .max()
                .unwrap_or(0)
                .max(width(title))
        })
        .collect();
    let rule = format!(
        "+{}\n",
        widths
            .iter()
            .map(|w| format!("{}+", "-".repeat(w + 2)))
            .collect::<String>()
    );
    let line = |cells: Vec<&str>| {
        let cells = cells
            .iter()
            .zip(columns)
            .zip(&widths)
            .map(|((cell, (_, align)), w)| {
                let pad = " ".repeat(w - width(cell));
                match align {
                    Align::Left => format!(" {cell}{pad} |"),
                    Align::Right => format!(" {pad}{cell} |"),
                }
            });
        format!("|{}\n", cells.collect::<String>())
    };
    let mut out = rule.clone();
    out += &line(columns.iter().map(|(title, _)| *title).collect());
    out += &rule;
    for row in rows {
        if row.is_empty() {
            out += &rule;
        } else {
            out += &line(row.iter().map(String::as_str).collect());
        }
    }
    out + &rule
}

pub fn meter(used: f64, cells: usize) -> String {
    let filled = ((used * cells as f64).round() as usize).min(cells);
    format!("[{}{}]", "#".repeat(filled), ".".repeat(cells - filled))
}

/// Columns a table takes up.
pub fn width(table: &str) -> usize {
    table.lines().next().map_or(0, |line| line.chars().count())
}

/// Cut to `max` characters, with a mark where something is missing.
pub fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max.saturating_sub(2)).collect();
    format!("{}..", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_line_up() {
        let text = render(
            &[("A", Align::Left), ("Used", Align::Right)],
            &[vec!["Clé".into(), "7%".into()]],
        );
        assert_eq!(
            text,
            "+-----+------+\n| A   | Used |\n+-----+------+\n| Clé |   7% |\n+-----+------+\n"
        );
        let split = render(
            &[("A", Align::Left)],
            &[vec!["x".into()], vec![], vec!["y".into()]],
        );
        assert_eq!(split, "+---+\n| A |\n+---+\n| x |\n+---+\n| y |\n+---+\n");
        assert_eq!(meter(0.5, 20), "[##########..........]");
    }
}

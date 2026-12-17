//! The contribution graph as a Battle City map: one cell per day,
//! level 0 is open floor and levels 1 to 4 are brick walls with that many hit points.

use serde::Deserialize;
use std::fmt;

pub const ROWS: usize = 7;

#[derive(Debug, PartialEq, Clone)]
pub struct Grid {
    pub cols: usize,
    cells: Vec<u8>, // column-major: index = col * ROWS + row
}

#[derive(Deserialize)]
struct Response {
    data: Data,
}
#[derive(Deserialize)]
struct Data {
    user: User,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    contributions_collection: Collection,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Collection {
    contribution_calendar: Calendar,
}
#[derive(Deserialize)]
struct Calendar {
    weeks: Vec<Week>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Week {
    contribution_days: Vec<Day>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Day {
    contribution_level: Level,
    weekday: usize, // 0 = Sunday
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Level {
    None,
    FirstQuartile,
    SecondQuartile,
    ThirdQuartile,
    FourthQuartile,
}

impl Grid {
    /// Parses the GitHub GraphQL response for `query.graphql`.
    pub fn from_json(json: &str) -> Result<Grid, String> {
        let res: Response = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let weeks = res.data.user.contributions_collection.contribution_calendar.weeks;
        if weeks.is_empty() {
            return Err("contribution calendar has no weeks".into());
        }
        let mut cells = vec![0; weeks.len() * ROWS];
        for (col, week) in weeks.iter().enumerate() {
            for day in &week.contribution_days {
                if day.weekday >= ROWS {
                    return Err(format!("weekday {} out of range", day.weekday));
                }
                cells[col * ROWS + day.weekday] = day.contribution_level as u8;
            }
        }
        Ok(Grid { cols: weeks.len(), cells })
    }

    pub fn level(&self, col: usize, row: usize) -> u8 {
        self.cells[col * ROWS + row]
    }

    /// A bullet lands on the wall: one hit point less.
    pub fn hit(&mut self, col: usize, row: usize) {
        let cell = &mut self.cells[col * ROWS + row];
        *cell = cell.saturating_sub(1);
    }

    pub fn clear(&mut self, col: usize, row: usize) {
        self.cells[col * ROWS + row] = 0;
    }

    pub fn walls_left(&self) -> usize {
        self.cells.iter().filter(|&&level| level > 0).count()
    }

    /// Builds a grid from the text `Display` prints, for tests.
    #[cfg(test)]
    pub fn from_text(text: &str) -> Grid {
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), ROWS);
        let cols = lines[0].len();
        let mut cells = vec![0; cols * ROWS];
        for (row, line) in lines.iter().enumerate() {
            assert_eq!(line.len(), cols);
            for (col, ch) in line.chars().enumerate() {
                cells[col * ROWS + row] = ch.to_digit(10).unwrap_or(0) as u8;
            }
        }
        Grid { cols, cells }
    }
}

impl fmt::Display for Grid {
    /// One line per weekday, `.` for open floor and the hit points for walls.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for row in 0..ROWS {
            for col in 0..self.cols {
                match self.level(col, row) {
                    0 => write!(f, ".")?,
                    n => write!(f, "{n}")?,
                }
            }
            writeln!(f)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(level: &str, weekday: usize) -> String {
        format!(r#"{{"contributionLevel":"{level}","weekday":{weekday}}}"#)
    }

    fn response(weeks: &[Vec<String>]) -> String {
        let weeks: Vec<String> = weeks
            .iter()
            .map(|d| format!(r#"{{"contributionDays":[{}]}}"#, d.join(",")))
            .collect();
        format!(
            r#"{{"data":{{"user":{{"contributionsCollection":{{"contributionCalendar":{{"weeks":[{}]}}}}}}}}}}"#,
            weeks.join(",")
        )
    }

    #[test]
    fn maps_levels_and_weekdays_and_pads_partial_weeks() {
        // First week starts on Friday, last week ends on Monday.
        let json = response(&[
            vec![day("NONE", 5), day("FOURTH_QUARTILE", 6)],
            vec![day("FIRST_QUARTILE", 0), day("SECOND_QUARTILE", 1)],
        ]);
        let grid = Grid::from_json(&json).unwrap();
        assert_eq!(grid.cols, 2);
        assert_eq!(grid.level(0, 0), 0); // missing day is floor
        assert_eq!(grid.level(0, 5), 0);
        assert_eq!(grid.level(0, 6), 4);
        assert_eq!(grid.level(1, 0), 1);
        assert_eq!(grid.level(1, 1), 2);
        assert_eq!(grid.level(1, 2), 0);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(Grid::from_json("not json").is_err());
        assert!(Grid::from_json(&response(&[])).is_err());
        assert!(Grid::from_json(&response(&[vec![day("NONE", 7)]])).is_err());
        assert!(Grid::from_json(&response(&[vec![day("BOGUS", 0)]])).is_err());
    }
}

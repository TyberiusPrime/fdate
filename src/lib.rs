pub fn is_string_iso_date(maybe_a_date: &str) -> bool {

    if maybe_a_date.len() != 10 {
        return false;
    }
    if maybe_a_date.chars().nth(4).unwrap() != '-' || maybe_a_date.chars().nth(7).unwrap() != '-' {
        return false;
    }
    for (i, c) in maybe_a_date.chars().enumerate() {
        if i == 4 || i == 7 {
            continue;
        }
        if !c.is_ascii_digit() {
            return false;
        }
    }
    true
}

pub fn parse_to_arguments_replace(
    cmd: &str,
    replacement: Option<&str>,
    add_if_not_found: bool,
) -> Vec<String> {
    let mut parsed = shell_words::split(cmd).expect("failed to parse search_cmd");
    if let Some(replacement) = replacement {
        let hit = parsed
            .iter()
            .enumerate()
            .find(|(_, x)| x == &"{}")
            .map(|x| x.0);
        match hit {
            Some(x) => {
                parsed[x] = replacement.to_string();
            }
            None => {
                if add_if_not_found {
                    parsed.push(replacement.to_string());
                }
            }
        }
    }
    parsed
}

/// Replace the digit at `col` of the ISO formatted `date`, advancing `col`.
/// Invalid dates are rejected (or, for month/day, fixed up by adjusting the next digit).
pub fn add_digit(col: &mut usize, digit: u8, date: &mut chrono::NaiveDate) {
    let str_date = format!("{}", date.format("%Y-%m-%d"));
    //replace char at col with digit
    let mut chars: Vec<char> = str_date.chars().collect();
    chars[*col] = std::char::from_digit(digit as u32, 10).unwrap();
    let new_str_date: String = chars.into_iter().collect();
    let mut new_date = chrono::NaiveDate::parse_from_str(&new_str_date, "%Y-%m-%d");

    if new_date.is_err() && ((*col == 5) || (*col == 8)) {
        let mut chars: Vec<char> = str_date.chars().collect();
        chars[*col] = std::char::from_digit(digit as u32, 10).unwrap();
        chars[*col + 1] = if digit == 0 { '1' } else { '0' };
        let new_str_date: String = chars.into_iter().collect();
        new_date = chrono::NaiveDate::parse_from_str(&new_str_date, "%Y-%m-%d");
    }

    if let Ok(new_date) = new_date {
        *date = new_date;
        *col += 1;
        if (*col == 4) || (*col == 7) {
            *col += 1;
        } else if *col == 4 + 3 + 3 {
            *col = 0;
        }
    }
}

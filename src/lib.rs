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

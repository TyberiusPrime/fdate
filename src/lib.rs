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

/// Error text for an argument we don't know - with a hint if it's an option
/// taking a value, written without '=' (as in '--title foo').
pub fn unknown_argument(arg: &str, value_options: &[&str]) -> String {
    if value_options.contains(&arg) {
        format!("'{}' needs a value: use {}=<value> (with '=', not a space)", arg, arg)
    } else {
        format!("Unknown argument '{}'", arg)
    }
}

/// An external command with '{}' date placeholders, as passed to --search / --query.
///
/// Split shell-style once, up front, so quoting errors are reported at startup
/// instead of on the first date change.
#[derive(Debug, Clone, PartialEq)]
pub struct DateCommand {
    args: Vec<String>,
}

impl DateCommand {
    pub fn parse(cmd: &str) -> anyhow::Result<DateCommand> {
        let args = shell_words::split(cmd)
            .map_err(|e| anyhow::anyhow!("Failed to parse command '{}': {}", cmd, e))?;
        if args.is_empty() {
            anyhow::bail!("Empty command");
        }
        Ok(DateCommand { args })
    }

    /// Every '{}' in every argument (also inside one, like '--date={}' or
    /// 'sh -c "khal list {}"') becomes the date. Without any '{}', the date is
    /// appended as the last argument.
    pub fn args_for(&self, date: &str) -> Vec<String> {
        let mut args: Vec<String> = self.args.iter().map(|a| a.replace("{}", date)).collect();
        if !self.args.iter().any(|a| a.contains("{}")) {
            args.push(date.to_string());
        }
        args
    }

    /// Run for `date`, returning stdout.
    ///
    /// A non-zero exit only counts as failure if the command also wrote to
    /// stderr - so 'grep' finding nothing (exit 1, silent) is just no results.
    pub fn run(&self, date: chrono::NaiveDate) -> anyhow::Result<String> {
        use anyhow::Context;
        let args = self.args_for(&date.format("%Y-%m-%d").to_string());
        let output = std::process::Command::new(&args[0])
            .args(&args[1..])
            .output()
            .with_context(|| format!("'{}' failed to run", args[0]))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() && !stderr.trim().is_empty() {
            anyhow::bail!(
                "'{}' failed ({}): {}",
                args[0],
                output.status,
                stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("")
            );
        }
        String::from_utf8(output.stdout).with_context(|| format!("'{}' output is not utf8", args[0]))
    }
}

/// Replace the digit at `col` of the displayed `date`, advancing `col`.
/// Invalid dates are rejected (or, for month/day, fixed up by adjusting the next digit).
/// The date is displayed as 'YYYY-mm-dd', or with `german` as 'dd.mm.yyyy'.
pub fn add_digit(col: &mut usize, digit: u8, date: &mut chrono::NaiveDate, german: bool) {
    // (format, columns where the fix-up may adjust the next digit, separator columns)
    let (format, fixup_cols, separator_cols) = if german {
        ("%d.%m.%Y", [0, 3], [2, 5])
    } else {
        ("%Y-%m-%d", [5, 8], [4, 7])
    };
    let str_date = format!("{}", date.format(format));
    //replace char at col with digit
    let mut chars: Vec<char> = str_date.chars().collect();
    chars[*col] = std::char::from_digit(digit as u32, 10).unwrap();
    let new_str_date: String = chars.into_iter().collect();
    let mut new_date = chrono::NaiveDate::parse_from_str(&new_str_date, format);

    if new_date.is_err() && fixup_cols.contains(col) {
        let mut chars: Vec<char> = str_date.chars().collect();
        chars[*col] = std::char::from_digit(digit as u32, 10).unwrap();
        chars[*col + 1] = if digit == 0 { '1' } else { '0' };
        let new_str_date: String = chars.into_iter().collect();
        new_date = chrono::NaiveDate::parse_from_str(&new_str_date, format);
    }

    if let Ok(new_date) = new_date {
        *date = new_date;
        *col += 1;
        if separator_cols.contains(col) {
            *col += 1;
        } else if *col == 10 {
            *col = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(cmd: &str) -> Vec<String> {
        DateCommand::parse(cmd).unwrap().args_for("2026-11-30")
    }

    fn type_digits(digits: &str, german: bool) -> (chrono::NaiveDate, usize) {
        let mut date = chrono::NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let mut col = 0;
        for d in digits.chars() {
            add_digit(&mut col, d.to_digit(10).unwrap() as u8, &mut date, german);
        }
        (date, col)
    }

    #[test]
    fn test_add_digit() {
        let ymd = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap();
        assert_eq!(type_digits("20270315", false), (ymd(2027, 3, 15), 0));
        assert_eq!(type_digits("1503", true), (ymd(2026, 3, 15), 6));
        assert_eq!(type_digits("15032027", true), (ymd(2027, 3, 15), 0));
        // day '31' => invalid in November, the '1' is ignored (cursor stays)
        assert_eq!(type_digits("31", true), (ymd(2026, 11, 30), 1));
        // month '13' => invalid, the '3' is ignored
        assert_eq!(type_digits("3013", true), (ymd(2026, 11, 30), 4));
    }

    #[test]
    fn test_unknown_argument() {
        let opts = ["--title", "--output-filename"];
        assert_eq!(
            unknown_argument("--output-filename", &opts),
            "'--output-filename' needs a value: use --output-filename=<value> (with '=', not a space)"
        );
        assert_eq!(unknown_argument("--nope", &opts), "Unknown argument '--nope'");
    }

    #[test]
    fn test_date_command_placeholders() {
        assert_eq!(args("cal {}"), vec!["cal", "2026-11-30"]);
        assert_eq!(args("cal"), vec!["cal", "2026-11-30"]);
        assert_eq!(args("cal --date={}"), vec!["cal", "--date=2026-11-30"]);
        assert_eq!(
            args("grep {} ~/cal/{}.txt"),
            vec!["grep", "2026-11-30", "~/cal/2026-11-30.txt"]
        );
        assert_eq!(
            args("sh -c 'khal list {} {}'"),
            vec!["sh", "-c", "khal list 2026-11-30 2026-11-30"]
        );
    }

    #[test]
    fn test_date_command_parse_errors() {
        assert!(DateCommand::parse("echo 'unbalanced").is_err());
        assert!(DateCommand::parse("   ").is_err());
    }

    #[test]
    fn test_date_command_run() {
        let date = chrono::NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let out = DateCommand::parse("echo day={}").unwrap().run(date).unwrap();
        assert_eq!(out, "day=2026-11-30\n");
        // silent non-zero exit (grep without match) is just empty output
        assert_eq!(DateCommand::parse("sh -c 'exit 1'").unwrap().run(date).unwrap(), "");
        let err = DateCommand::parse("sh -c 'echo broken >&2; exit 2'")
            .unwrap()
            .run(date)
            .unwrap_err();
        assert!(format!("{}", err).contains("broken"));
        assert!(DateCommand::parse("does-not-exist-fdate").unwrap().run(date).is_err());
    }
}

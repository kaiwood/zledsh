use super::Invocation;
use super::descriptors::Descriptors;

impl Invocation<'_> {
    pub(super) fn print_builtin(&mut self, args: &[String], descriptors: &Descriptors) -> u8 {
        match print(args).and_then(|text| descriptors[1].write(&text).map_err(|e| e.to_string())) {
            Ok(()) => 0,
            Err(error) => {
                self.report(&descriptors[2], &format!("print: {error}"));
                1
            }
        }
    }
}

fn print(args: &[String]) -> Result<String, String> {
    let mut args = args.iter().peekable();
    let (mut newline, mut raw) = (true, false);
    while let Some(option) = args.next_if(|arg| arg.starts_with('-') && arg.len() > 1) {
        if option == "--" {
            break;
        }
        for flag in option[1..].chars() {
            match flag {
                'n' => newline = false,
                'r' => raw = true,
                _ => return Err(format!("unsupported option: -{flag}")),
            }
        }
    }
    let mut output = String::new();
    for (index, arg) in args.enumerate() {
        if index != 0 {
            output.push(' ');
        }
        if raw {
            output.push_str(arg);
            continue;
        }
        let mut chars = arg.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                output.push(ch);
                continue;
            }
            let escaped = match chars.next() {
                Some('a') => '\x07',
                Some('b') => '\x08',
                Some('c') => return Ok(output),
                Some('e') => '\x1b',
                Some('f') => '\x0c',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some('v') => '\x0b',
                Some('\\') => '\\',
                Some(other) => {
                    output.push('\\');
                    other
                }
                None => '\\',
            };
            output.push(escaped);
        }
    }
    if newline {
        output.push('\n');
    }
    Ok(output)
}

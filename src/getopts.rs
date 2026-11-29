pub(crate) struct Step {
    pub index: usize,
    pub offset: usize,
    pub option: char,
    pub argument: Option<Vec<u8>>,
    pub diagnostic: Option<String>,
    pub status: u8,
}

pub(crate) fn next(spec: &str, parameters: &[&[u8]], index: usize, offset: usize) -> Step {
    let mut step = Step {
        index,
        offset: 0,
        option: '?',
        argument: None,
        diagnostic: None,
        status: 1,
    };
    let Some(word) = parameters.get(index - 1) else {
        step.index = parameters.len() + 1;
        return step;
    };
    if *word == b"--" {
        step.index += 1;
        return step;
    }
    let Some(options) = word
        .strip_prefix(b"-")
        .filter(|options| !options.is_empty())
    else {
        return step;
    };
    let Some(options) = options.get(offset..).filter(|options| !options.is_empty()) else {
        return step;
    };
    // Read only the option character: the rest can be an opaque argument.
    let option = (1..=options.len().min(4))
        .find_map(|len| std::str::from_utf8(&options[..len]).ok()?.chars().next());
    let width = option.map_or(1, char::len_utf8);
    let (option_bytes, rest) = options.split_at(width);
    if rest.is_empty() {
        step.index += 1;
    } else {
        step.offset = offset + width;
    }
    step.status = 0;
    let silent = spec.starts_with(':');
    let mut letters = spec.trim_start_matches(':').chars().peekable();
    let supported = option
        .filter(|&option| option != ':' && option != '?' && letters.any(|letter| letter == option));
    if let Some(option) = supported {
        if letters.peek() != Some(&':') {
            step.option = option;
        } else if !rest.is_empty() {
            step.index += 1;
            step.offset = 0;
            step.option = option;
            step.argument = Some(rest.to_vec());
        } else if let Some(argument) = parameters.get(index) {
            step.index += 1;
            step.option = option;
            step.argument = Some(argument.to_vec());
        } else if silent {
            step.option = ':';
            step.argument = Some(option_bytes.to_vec());
        } else {
            step.diagnostic = Some(format!("option -{option} requires an argument"));
        }
    } else {
        if silent {
            step.argument = Some(option_bytes.to_vec());
        } else {
            let label = String::from_utf8_lossy(option_bytes);
            step.diagnostic = Some(format!("unknown option: -{label}"));
        }
    }
    step
}

const CURL_VALUED: &str = "AbcCdDeEFhHKmoPQrtTuUwxXyYz";

const CURL_NOT_DOWNLOADED: [&str; 15] = [
    "referer",
    "proxy",
    "preproxy",
    "doh-url",
    "header",
    "proxy-header",
    "user-agent",
    "data",
    "data-raw",
    "data-binary",
    "data-urlencode",
    "json",
    "form",
    "form-string",
    "upload-file",
];

const WGET_VALUED: &str = "aABDeiIlnoOPQRtTUwX";

pub(crate) fn saved_to(program: &str, args: &[String]) -> Vec<String> {
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut saved = Vec::new();
    if let Some(at) = args.iter().position(|a| a.eq_ignore_ascii_case("-outfile")) {
        let end = args.len().min(at + 2);
        saved.extend(args.drain(at..end).nth(1).map(str::to_owned));
    }
    match program {
        "curl" => {
            let mut words = args.iter().copied().peekable();
            while words.peek().is_some() {
                saved.extend(curl(&mut words));
            }
        }
        "wget" => saved.extend(wget(&args)),
        _ => {}
    }
    saved.retain(|file| file != "-");
    saved
}

fn long(word: &str) -> Option<(&str, Option<&str>)> {
    let long = word.strip_prefix("--")?;
    Some(match long.split_once('=') {
        Some((flag, value)) => (flag, Some(value)),
        None => (long, None),
    })
}

fn curl<'a>(words: &mut impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut outputs = Vec::new();
    let mut remote = Vec::new();
    let (mut folder, mut all, mut keeps, mut ended) = (None, false, false, false);
    while let Some(word) = words.next() {
        if ended || word == "-" || !word.starts_with('-') {
            remote.extend(remote_name(word));
        } else if word == "--" {
            ended = true;
        } else if ["-:", "--next"].contains(&word) {
            break;
        } else if let Some((flag, joined)) = long(word) {
            let mut value = || joined.or_else(|| words.next());
            match flag.strip_prefix("expand-").unwrap_or(flag) {
                "output" => outputs.extend(value().map(Some)),
                "output-dir" => folder = value().filter(|name| !name.is_empty()),
                "url" => remote.extend(value().and_then(remote_name)),
                "remote-name" => outputs.push(None),
                "remote-name-all" => all = true,
                "no-clobber" => keeps = true,
                flag if CURL_NOT_DOWNLOADED.contains(&flag) => {
                    value();
                }
                _ => {}
            }
        } else {
            for (at, letter) in word.char_indices().skip(1) {
                if letter == 'O' {
                    outputs.push(None);
                } else if CURL_VALUED.contains(letter) {
                    let rest = &word[at + 1..];
                    let value = Some(rest).filter(|r| !r.is_empty());
                    let value = value.or_else(|| words.next());
                    if letter == 'o' {
                        outputs.extend(value.map(Some));
                    }
                    break;
                }
            }
        }
    }
    (0..outputs.len().max(remote.len()))
        .filter_map(|at| {
            let file = match outputs.get(at) {
                Some(Some(file)) if *file == "-" => return None,
                Some(Some(file)) => (*file).to_owned(),
                Some(None) => remote.get(at).filter(|_| !keeps)?.clone(),
                None => remote.get(at).filter(|_| all && !keeps)?.clone(),
            };
            Some(match folder {
                Some(folder) => format!("{}/{file}", folder.trim_end_matches(['/', '\\'])),
                None => file,
            })
        })
        .collect()
}

fn remote_name(word: &str) -> Option<String> {
    let address = word.split(['?', '#']).next()?;
    let (schemed, rest) = match address.split_once("://") {
        Some((_, rest)) => (true, rest),
        None => (false, address),
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let hosted = host == "localhost" || (host.contains('.') && !host.starts_with('.'));
    if !schemed && (!hosted || path.is_empty()) {
        return None;
    }
    let last = path.rsplit('/').find(|piece| !piece.is_empty());
    Some(last.unwrap_or("curl_response").to_owned())
}

fn wget(args: &[&str]) -> Vec<String> {
    let mut saved: Vec<String> = Vec::new();
    let mut words = args.iter().copied();
    while let Some(word) = words.next() {
        let given = if word == "--" {
            break;
        } else if let Some((flag, joined)) = long(word) {
            if flag.len() >= "output-d".len() && "output-document".starts_with(flag) {
                joined.or_else(|| words.next())
            } else if flag.len() >= "exe".len() && "execute".starts_with(flag) {
                joined.or_else(|| words.next()).and_then(wgetrc_document)
            } else {
                None
            }
        } else if let Some(letters) = word.strip_prefix('-') {
            let valued = letters.find(|letter| WGET_VALUED.contains(letter));
            valued.and_then(|at| {
                let rest = &letters[at + 1..];
                let value = Some(rest).filter(|r| !r.is_empty());
                let value = value.or_else(|| words.next());
                match &letters[at..=at] {
                    "O" => value,
                    "e" => value.and_then(wgetrc_document),
                    _ => None,
                }
            })
        } else {
            None
        };
        if let Some(file) = given {
            if !saved.iter().any(|held| held == file) {
                saved.push(file.to_owned());
            }
        }
    }
    saved
}

fn wgetrc_document(command: &str) -> Option<&str> {
    let (key, value) = command.split_once('=')?;
    let key = key.trim().replace(['-', '_'], "");
    key.eq_ignore_ascii_case("outputdocument")
        .then(|| value.trim())
}

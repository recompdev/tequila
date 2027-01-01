//! One persisted switch for the Native menu and the launcher. DLSSNR-AMD
//! keeps the global switch in [RenoDX], even for a chain of layers.
pub const SWITCH: &str = "NeuralUplift";
pub fn section(line: &str) -> Option<String> {
    Some(
        line.trim_start_matches('\u{feff}')
            .trim()
            .strip_prefix('[')?
            .split_once(']')?
            .0
            .trim()
            .to_ascii_lowercase(),
    )
}
pub fn pair(line: &str) -> Option<(&str, &str)> {
    let (k, v) = line.split([';', '#']).next()?.split_once('=')?;
    Some((k.trim(), v.trim()))
}
// Change a single value, without reformatting comments, keys or unrelated sections.
pub fn replace(ini: &str, scope: &str, key: &str, value: &str) -> String {
    let eol = if ini.contains("\r\n") { "\r\n" } else { "\n" };
    let mut active = false;
    let mut insert = None;
    let mut field = None;
    let mut offset = 0;
    for line in ini.split_inclusive('\n') {
        if let Some(s) = section(line) {
            active = s.eq_ignore_ascii_case(scope);
        } else if active && pair(line).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)) {
            let begin = line.find('=').unwrap() + 1;
            let end = line[begin..]
                .find([';', '#', '\r', '\n'])
                .map_or(line.len(), |i| begin + i);
            let text = &line[begin..end];
            let left = text.len() - text.trim_start().len();
            field = Some(offset + begin + left..offset + begin + text.trim_end().len().max(left));
        }
        offset += line.len();
        if active {
            insert = Some(offset);
        }
    }
    let mut out = ini.to_owned();
    if let Some(pos) = field {
        out.replace_range(pos, value);
    } else {
        let at = insert.unwrap_or(ini.len());
        let mut extra = String::new();
        if at > 0 && !ini[..at].ends_with('\n') {
            extra.push_str(eol);
        }
        if insert.is_none() {
            extra.push_str(&format!("[{scope}]{eol}"));
        }
        extra.push_str(&format!("{key} = {value}{eol}"));
        out.insert_str(at, &extra);
    }
    out
}


// Match the plugin's accepted booleans and last valid assignment.
// Upstream defaults to on when the key is absent.
pub fn enabled(ini: &str) -> bool {
    let mut in_section = false;
    let mut on = true;
    for line in ini.lines() {
        if let Some(name) = section(line) {
            in_section = name == "renodx";
        } else if in_section && let Some((key, value)) = pair(line) && key.eq_ignore_ascii_case(SWITCH) {
            match value.to_ascii_lowercase().as_str() {
                "1" | "true" | "on" | "yes" => on = true,
                "0" | "false" | "off" | "no" => on = false,
                _ => {}
            }
        }
    }
    on
}

pub fn set_enabled(ini: &str, on: bool) -> String {
    replace(ini, "RenoDX", SWITCH, if on { "1" } else { "0" })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plugin_switch_is_global_and_preserves_other_layers_and_keys() {
        let ini = "\u{feff}[Network]\r\nModel=CC_SMALL_FP8\r\n[RenoDX]\r\nEnabled=1\r\nNeuralUplift = on ; keep\r\nNRToggleKey=F6\r\n[Layer1]\r\nNeuralUplift=0\r\n";
        assert!(enabled(ini));
        let disabled = set_enabled(ini, false);
        assert_eq!(disabled, ini.replace("on ;", "0 ;"));
        assert!(!enabled(&disabled));
        assert!(enabled(&set_enabled(&disabled, true)));
        assert!(enabled("[RenoDX]\nEnabled=0"));
        assert!(!enabled("[renodx]\nNeuralUplift=ON\nneuraluplift=no\nNeuralUplift=unknown"));
        assert_eq!(set_enabled("[Layer3]\nEnabled=1",false), "[Layer3]\nEnabled=1\n[RenoDX]\nNeuralUplift = 0\n");
    }
}

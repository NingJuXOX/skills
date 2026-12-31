use crate::Win32Error;
use win_ui_pilot_protocol::{CoordUnit, UiaNode, UiaSelector};

pub(crate) fn coordinate(value: f64, unit: CoordUnit, extent: u32, dpi: u32) -> Result<i32, Win32Error> {
    if !value.is_finite() {
        return Err(Win32Error::Api("coordinate must be finite".into()));
    }
    let physical = match unit {
        CoordUnit::Logical => value * f64::from(if dpi == 0 { 96 } else { dpi }) / 96.0,
        CoordUnit::Physical => value,
        CoordUnit::Relative => value.clamp(0.0, 1.0) * f64::from(extent.saturating_sub(1)),
    }
    .round();
    if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&physical) {
        return Err(Win32Error::Api("coordinate exceeds Win32 range".into()));
    }
    Ok(physical as i32)
}

pub(crate) fn pack_point(x: i32, y: i32) -> isize {
    ((y as u16 as isize) << 16) | (x as u16 as isize)
}

/// Microsoft C runtime backslash and quote rules, including trailing backslashes.
pub(crate) fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c.is_whitespace() || c == '"') {
        return arg.to_owned();
    }
    let mut output = String::from("\"");
    let mut slashes = 0;
    for ch in arg.chars() {
        if ch == '\\' {
            slashes += 1;
        } else {
            output.extend(std::iter::repeat_n('\\', if ch == '"' { slashes * 2 + 1 } else { slashes }));
            output.push(ch);
            slashes = 0;
        }
    }
    output.extend(std::iter::repeat_n('\\', slashes * 2));
    output.push('"');
    output
}

pub(crate) fn bgra_to_rgba(bytes: &mut [u8]) {
    let pixels = bytes.as_chunks_mut::<4>().0;
    let opaque = pixels.iter().all(|p| p[3] == 0) && pixels.iter().any(|p| p[..3].iter().any(|&v| v != 0));
    for pixel in pixels {
        pixel.swap(0, 2);
        if opaque {
            pixel[3] = 255;
        }
    }
}

pub(crate) fn key_vk(key: &str) -> Option<u16> {
    let upper = key.to_ascii_uppercase();
    Some(match upper.as_str() {
        "ENTER" => 0x0d,
        "TAB" => 0x09,
        "ESCAPE" => 0x1b,
        "SPACE" => 0x20,
        "BACKSPACE" => 0x08,
        "DELETE" => 0x2e,
        "UP" => 0x26,
        "DOWN" => 0x28,
        "LEFT" => 0x25,
        "RIGHT" => 0x27,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" => 0x21,
        "PAGEDOWN" => 0x22,
        _ if upper.len() == 1 && upper.as_bytes()[0].is_ascii_alphanumeric() => upper.as_bytes()[0] as u16,
        _ => {
            let number: u16 = upper.strip_prefix('F')?.parse().ok()?;
            if !(1..=12).contains(&number) {
                return None;
            }
            0x70 + number - 1
        }
    })
}

pub(crate) fn selector_matches(node: &UiaNode, selector: &UiaSelector) -> bool {
    fn equal(filter: &Option<String>, actual: &str) -> bool {
        filter.as_ref().is_none_or(|s| s.to_lowercase() == actual.to_lowercase())
    }
    equal(&selector.name, &node.name)
        && selector
            .name_contains
            .as_ref()
            .is_none_or(|s| node.name.to_lowercase().contains(&s.to_lowercase()))
        && equal(&selector.automation_id, &node.automation_id)
        && equal(&selector.control_type, &node.control_type)
}

#[cfg(test)]
mod tests {
    use super::*;
    use win_ui_pilot_protocol::Rect;

    #[test]
    fn coordinates_scale_round_clamp_and_reject_invalid_values() {
        assert_eq!(coordinate(10.5, CoordUnit::Logical, 100, 144).unwrap(), 16);
        assert_eq!(coordinate(-10.5, CoordUnit::Physical, 100, 144).unwrap(), -11);
        assert_eq!(coordinate(0.5, CoordUnit::Relative, 100, 144).unwrap(), 50);
        assert_eq!(coordinate(-1.0, CoordUnit::Relative, 100, 96).unwrap(), 0);
        assert_eq!(coordinate(2.0, CoordUnit::Relative, 100, 96).unwrap(), 99);
        assert_eq!(coordinate(1.0, CoordUnit::Relative, 0, 96).unwrap(), 0);
        assert_eq!(coordinate(12.0, CoordUnit::Logical, 100, 0).unwrap(), 12);
        assert!(coordinate(f64::NAN, CoordUnit::Physical, 100, 96).is_err());
        assert!(coordinate(f64::MAX, CoordUnit::Logical, 100, 192).is_err());
        assert_eq!(pack_point(-1, -2) as u32, 0xfffe_ffff);
    }

    #[test]
    fn windows_argv_quoting() {
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg("simple"), "simple");
        assert_eq!(quote_arg(r"C:\plain\"), r"C:\plain\");
        assert_eq!(quote_arg(r"C:\with space\"), "\"C:\\with space\\\\\"");
        assert_eq!(quote_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote_arg("a\\\"b"), "\"a\\\\\\\"b\"");
        assert_eq!(quote_arg("a\tb"), "\"a\tb\"");
    }

    #[test]
    fn alpha_normalization_preserves_real_alpha_and_black_transparency() {
        let mut zero_alpha = [1, 2, 3, 0, 0, 0, 0, 0];
        bgra_to_rgba(&mut zero_alpha);
        assert_eq!(zero_alpha, [3, 2, 1, 255, 0, 0, 0, 255]);
        let mut mixed = [1, 2, 3, 0, 4, 5, 6, 128];
        bgra_to_rgba(&mut mixed);
        assert_eq!(mixed, [3, 2, 1, 0, 6, 5, 4, 128]);
        let mut black = [0; 4];
        bgra_to_rgba(&mut black);
        assert_eq!(black, [0; 4]);
    }

    #[test]
    fn named_keys_and_function_key_boundaries() {
        for (key, vk) in [
            ("Enter", 13),
            ("TAB", 9),
            ("Escape", 27),
            ("Space", 32),
            ("Backspace", 8),
            ("Delete", 46),
            ("Up", 38),
            ("Down", 40),
            ("Left", 37),
            ("Right", 39),
            ("Home", 36),
            ("End", 35),
            ("PageUp", 33),
            ("PageDown", 34),
            ("F1", 112),
            ("F12", 123),
            ("a", 65),
            ("Z", 90),
            ("0", 48),
            ("9", 57),
        ] {
            assert_eq!(key_vk(key), Some(vk), "{key}");
        }
        for key in ["", "F0", "F13", "F65535", "unknown", "é"] {
            assert_eq!(key_vk(key), None);
        }
    }

    #[test]
    fn selector_filters_are_combined_case_insensitively() {
        let node = UiaNode {
            name: "Save File".into(),
            automation_id: "SaveButton".into(),
            control_type: "Button".into(),
            bounding_rect: Rect::default(),
            client_center_x: 0,
            client_center_y: 0,
            is_enabled: true,
            depth: 0,
        };
        let mut selector = UiaSelector {
            name: Some("SAVE FILE".into()),
            name_contains: Some("fIlE".into()),
            automation_id: Some("savebutton".into()),
            control_type: Some("BUTTON".into()),
            index: 0,
        };
        assert!(selector_matches(&node, &selector));
        selector.name_contains = Some("Open".into());
        assert!(!selector_matches(&node, &selector));
        assert!(selector_matches(&node, &UiaSelector::default()));
    }
}

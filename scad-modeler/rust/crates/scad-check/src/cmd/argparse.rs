//! Token helpers shared by the Python-argparse-compatible parsers (check-plan, validation-log).

pub(super) fn option_name(token: &str) -> (&str, Option<&str>) {
    token
        .split_once('=')
        .map_or((token, None), |(name, value)| (name, Some(value)))
}

pub(super) fn looks_like_option(token: &str) -> bool {
    if !token.starts_with('-') || token == "-" {
        return false;
    }
    let Some(number) = token.strip_prefix('-') else {
        return true;
    };
    let is_integer = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    let is_decimal = number.split_once('.').is_some_and(|(whole, fraction)| {
        fraction.bytes().all(|byte| byte.is_ascii_digit())
            && !fraction.is_empty()
            && whole.bytes().all(|byte| byte.is_ascii_digit())
    });
    !(is_integer || is_decimal)
}

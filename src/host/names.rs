//! Names for guests whose own name is already somebody's here.
//!
//! Nobody likes being "Amy 2", so the phone page asks what to call them,
//! with a few ideas, or lets them say they're that same Amy on a phone that
//! forgot them. Pages from before 0.5.3 can't ask: there they still get a
//! number.

use super::rotation::MAX_NAME_CHARS;

/// After the name of someone who says they're a guest already here, until
/// the host has answered.
const NEW_PHONE: &str = " (new phone)";

/// `name` with `end`, cut if needed to stay within the longest name.
fn with_end(name: &str, end: &str) -> String {
    let room = MAX_NAME_CHARS - end.chars().count();
    let base: String = name.chars().take(room).collect();
    format!("{}{end}", base.trim_end())
}

/// `name`, numbered so that nobody has it: "Ann 2", or "Table 7 (2)".
pub fn numbered(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let brackets = name.ends_with(|c: char| c.is_ascii_digit());
    (2u32..)
        .map(|n| {
            if brackets {
                with_end(name, &format!(" ({n})"))
            } else {
                with_end(name, &format!(" {n}"))
            }
        })
        .find(|n| !taken(n))
        .expect("some number is free")
}

/// "Ann (new phone)".
pub fn new_phone(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let name = with_end(name, NEW_PHONE);
    if taken(&name) {
        numbered(&name, taken)
    } else {
        name
    }
}

pub fn is_new_phone(name: &str) -> bool {
    name.contains(NEW_PHONE)
}

/// Other names to offer someone called `name`, none of them taken.
pub fn ideas(name: &str, taken: impl Fn(&str) -> bool) -> Vec<String> {
    [
        format!("Superstar {name}"),
        format!("DJ {name}"),
        format!("{name} the Great"),
        format!("{name} from work"),
        format!("Big {name}"),
        format!("{name} the Legend"),
    ]
    .into_iter()
    .filter(|n| n.chars().count() <= MAX_NAME_CHARS && !taken(n))
    .take(4)
    .collect()
}

/// Is `name` the name `asked`, or one made from it by [`numbered`] or
/// [`new_phone`]?
pub fn same_name(name: &str, asked: &str) -> bool {
    let (name, asked) = (name.to_lowercase(), asked.to_lowercase());
    if name == asked {
        return true;
    }
    let whole = name.chars().count();
    let base = if let Some((base, _)) = name.split_once(NEW_PHONE) {
        base
    } else {
        let Some((base, end)) = name.rsplit_once(' ') else {
            return false;
        };
        let number = end.trim_start_matches('(').trim_end_matches(')');
        if !number.parse::<u32>().is_ok_and(|n| n >= 2) {
            return false;
        }
        base
    };
    // (A long name was cut to make room for its ending.)
    base == asked || asked.starts_with(base) && whole + 1 >= MAX_NAME_CHARS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_for_someone_whose_name_is_taken() {
        let none = |_: &str| false;
        assert_eq!(new_phone("Amy", none), "Amy (new phone)");
        assert_eq!(
            new_phone("Amy", |n| n == "Amy (new phone)"),
            "Amy (new phone) 2"
        );
        for n in ["Amy", "AMY 2", "amy (new phone)", "Amy (new phone) 2"] {
            assert!(same_name(n, "Amy"), "{n}");
        }
        assert!(!same_name("Amy from work", "Amy") && !same_name("Amy 1", "Amy"));
        let long = "x".repeat(MAX_NAME_CHARS);
        let phone = new_phone(&long, none);
        assert_eq!(phone.chars().count(), MAX_NAME_CHARS);
        assert!(is_new_phone(&phone) && same_name(&phone, &long));
        let got = ideas("Amy", |n| n == "DJ Amy");
        assert_eq!(got.len(), 4);
        assert!(got.contains(&"Amy from work".into()) && !got.contains(&"DJ Amy".into()));
        assert!(ideas(&long, none).is_empty());
    }
}

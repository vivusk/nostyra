//! What a script holds in a field, see `controls`.

use nostyra_core_kit::Input;

const BUTTONS: [&str; 16] = [
    "B", "Y", "SELECT", "START", "UP", "DOWN", "LEFT", "RIGHT", "A", "X", "L", "R", "L2", "R2",
    "L3", "R3",
];

fn to_stick(text: &str) -> i16 {
    (text.parse::<f32>().unwrap_or(0.0) * 32767.0) as i16
}

/// What the script holds in a field.
pub fn input(script: &str, field: u64) -> Input {
    let mut input = Input::NONE;
    input.devices[1..].fill(0);
    for line in script.split([';', '\n']) {
        let mut words = line.split_whitespace();
        let fields = words.next().unwrap_or("");
        let (from, to) = fields.split_once('-').unwrap_or((fields, fields));
        let [Ok(from), Ok(to)] = [from, to].map(str::parse::<u64>) else {
            continue;
        };
        if !(from..=to).contains(&field) {
            continue;
        }
        for word in words {
            if let Some(button) = BUTTONS.iter().position(|name| *name == word) {
                input.pads[0] |= 1 << button;
            }
            let Some((name, value)) = word.split_once('=') else {
                continue;
            };
            if let Some(axis) = ["LX", "LY", "RX", "RY"].iter().position(|it| *it == name) {
                input.sticks[0][axis] = to_stick(value);
            }
            if let ("P", Some((x, y))) = (name, value.split_once(',')) {
                input.pointer = Some([to_stick(x), to_stick(y)]);
            }
        }
    }
    input
}

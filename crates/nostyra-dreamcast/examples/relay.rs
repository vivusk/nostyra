//! One runner of a relay race: `web/relay.mjs` hands a state from build to build, a frame
//! each. Reads orders from its input: `L`, the size and a state to load; `R` and the buttons
//! for one frame. It answers a frame with the size and the state behind it.

use std::cell::RefCell;
use std::error::Error;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use nostyra_core_kit::web_player::WebPlayer;
use nostyra_core_kit::Outputs;
use nostyra_dreamcast_libretro::console::Console;

thread_local! {
    static FILES: RefCell<Vec<File>> = const { RefCell::new(Vec::new()) };
}

fn read_file(number: u32, offset: u64, to: &mut [u8]) -> bool {
    FILES.with_borrow_mut(|files| {
        files.get_mut(number as usize).is_some_and(|file| {
            file.seek(SeekFrom::Start(offset)).is_ok() && file.read_exact(to).is_ok()
        })
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let game = std::env::args().nth(1).ok_or("usage: relay <game>")?;
    let game = Path::new(&game);
    let mut player = WebPlayer::<Console>::new(read_file);
    let mut offer = |name: &str, file: File| -> Result<(), Box<dyn Error>> {
        let len = file.metadata()?.len();
        let number = FILES.with_borrow_mut(|files| {
            files.push(file);
            files.len() as u32 - 1
        });
        player.buffer(name.len()).copy_from_slice(name.as_bytes());
        player.add_file(number, len);
        Ok(())
    };
    for entry in std::fs::read_dir(game.parent().ok_or("no folder")?)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            offer(
                &entry.file_name().to_string_lossy(),
                File::open(entry.path())?,
            )?;
        }
    }
    let name = game.file_name().unwrap_or_default().to_string_lossy();
    player.buffer(name.len()).copy_from_slice(name.as_bytes());
    if !player.start(name.len()) {
        return Err("the game does not start".into());
    }
    let mut orders = std::io::stdin().lock();
    let mut answers = std::io::stdout().lock();
    let mut order = [0; 5];
    while orders.read_exact(&mut order).is_ok() {
        let number = u32::from_le_bytes([order[1], order[2], order[3], order[4]]);
        if order[0] == b'L' {
            orders.read_exact(player.buffer(number as usize))?;
            if !player.load_state() {
                return Err("the state does not load".into());
            }
        } else {
            player.set_pad(0, number as u16, [0; 4]);
            player.run(Outputs {
                video: true,
                audio: true,
            });
            let size = player.save_state();
            answers.write_all(&(size as u32).to_le_bytes())?;
            answers.write_all(player.answered())?;
            answers.flush()?;
        }
    }
    Ok(())
}

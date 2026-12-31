//! Helps with one fire at a time.

use super::{Puzzle, logic::Board, logic::cells};

/// What a hint changes on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    /// A fire belongs on this cell.
    Place(u8),
    /// The fire on this cell is wrong.
    Remove(u8),
}

/// A wrong fire if there is one, else the next fire that logic finds. `None` when the board
/// is solved.
pub fn hint(p: &Puzzle, fires: &[u8]) -> Option<Hint> {
    let board = Board::new(u32::from(p.size), &p.areas, &p.night);
    let solution = board.solutions(1).first().copied()?;
    let is_right = |cell: u8| cell < 64 && solution & (1 << cell) != 0;
    if let Some(wrong) = fires.iter().copied().find(|cell| !is_right(*cell)) {
        return Some(Hint::Remove(wrong));
    }
    let mut state = board.start();
    for cell in fires {
        board.place(&mut state, u32::from(*cell));
    }
    let next = board
        .next_fire(&mut state)
        .or_else(|| cells(solution & !state.fires).next())?;
    u8::try_from(next).ok().map(Hint::Place)
}

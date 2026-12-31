//! Choreographies: a character's own moves, in order, to the beat.

use tuisonic_domain::{Lang, Text, bad_step, unknown_move};

use crate::library::Anim;

/// Most moves of a character, steps of a routine and times a step is repeated.
pub(crate) const MAX_MOVES: usize = 16;
const MAX_STEPS: usize = 256;
const MAX_TIMES: u32 = 64;

/// A routine, which starts again when it ends.
#[derive(Debug)]
pub(crate) struct Choreo {
    moves: Vec<Anim>,
    steps: Vec<Step>,
}

/// One move, some times in a row.
#[derive(Clone, Copy, Debug)]
struct Step {
    /// Index of the move.
    of: usize,
    /// Beat of the routine where the step ends.
    end: u32,
}

impl Choreo {
    /// Reads `steps`, each a name in `names` or `name xN` to repeat it. The
    /// moves are in the order of their names.
    pub(crate) fn new(
        names: &[&String],
        moves: Vec<Anim>,
        steps: &[String],
        lang: Lang,
    ) -> Result<Self, String> {
        if steps.is_empty() {
            return Err(Text::NoSteps.get(lang).into());
        }
        if steps.len() > MAX_STEPS {
            return Err(Text::TooManySteps.get(lang).into());
        }
        let mut end = 0;
        let mut read = Vec::with_capacity(steps.len());
        for text in steps {
            let mut words = text.split_whitespace();
            let name = words.next();
            let times = match (words.next(), words.next()) {
                (None, _) => Some(1),
                (Some(times), None) => times
                    .strip_prefix('x')
                    .and_then(|n| n.parse().ok())
                    .filter(|n| (1..=MAX_TIMES).contains(n)),
                _ => None,
            };
            let (Some(name), Some(times)) = (name, times) else {
                return Err(bad_step(lang, text));
            };
            let of = names.iter().position(|n| *n == name);
            let Some((of, beats)) = of.and_then(|i| Some((i, moves.get(i)?.beats))) else {
                return Err(unknown_move(lang, name));
            };
            end += beats * times;
            read.push(Step { of, end });
        }
        Ok(Self { moves, steps: read })
    }

    /// The move of a beat of the song: its index, its strip and the frame.
    pub(crate) fn at(&self, beat: f64) -> Option<(usize, &Anim, u32)> {
        let length = self.steps.last()?.end;
        let beat = beat.rem_euclid(f64::from(length));
        let i = self.steps.partition_point(|s| f64::from(s.end) <= beat);
        let step = self.steps.get(i)?;
        let start = i.checked_sub(1).map_or(0, |i| self.steps[i].end);
        let anim = self.moves.get(step.of)?;
        Some((step.of, anim, anim.frame_on(beat - f64::from(start))))
    }
}

#[cfg(test)]
mod tests;

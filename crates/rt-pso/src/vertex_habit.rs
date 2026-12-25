// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx
//! How a game feeds the inputs of its vertex shaders. Where a buffer holds integers and the shader declares floats, or the
//! other way round, the draw needs a form of the shader of its own (`vin_u`, `vin_s` of the pipeline's key), which nothing
//! says before the draw. But a game has one vertex format for a thing: in Breath of the Wild and Tears of the Kingdom the
//! bone indices of every skinned figure are integers in input 6. What [`SHADERS`] shaders were given for an input, and none
//! otherwise, the next one with that input is expected to be given too.

use std::collections::HashSet;

/// NVN's vertex inputs.
const INPUTS: usize = 16;
/// As many shaders say what an input is.
const SHADERS: u32 = 4;

/// What one input is given: its bits of `vin_u` and `vin_s`, the converted ones 16 higher.
type Form = u8;
const MIXED: Form = u8::MAX;

#[derive(Clone, Copy, Default)]
struct Input {
    form: Form,
    shaders: u32,
}

#[derive(Default)]
pub struct VertexHabit {
    inputs: [Input; INPUTS],
    seen: HashSet<(u64, Form, u8)>,
}

fn form(at: usize, u: u32, s: u32) -> Form {
    let two = |bits: u32| (bits >> at & 1 | (bits >> (at + 16) & 1) << 1) as Form;
    two(u) | two(s) << 2
}

impl VertexHabit {
    /// A draw's vertex shader, which reads the inputs `reads`, was given them in this form. Whether an input is settled now
    /// that was not, or no longer is.
    pub fn drawn(&mut self, shader: u64, reads: u32, u: u32, s: u32) -> bool {
        let mut moved = false;
        for at in (0..INPUTS).filter(|at| reads >> at & 1 != 0) {
            let now = form(at, u, s);
            let input = &mut self.inputs[at];
            if input.form == MIXED || !self.seen.insert((shader, now, at as u8)) {
                continue;
            }
            let was = input.settled();
            if input.shaders == 0 || input.form == now {
                (input.form, input.shaders) = (now, input.shaders + 1);
            } else {
                input.form = MIXED;
            }
            moved |= was != input.settled();
        }
        moved
    }

    /// `vin_u` and `vin_s` of a shader that reads the inputs `reads`, as far as they are known: 0 as it declares them.
    pub fn of(&self, reads: u32) -> (u32, u32) {
        let (mut u, mut s) = (0, 0);
        for (at, input) in self.inputs.iter().enumerate() {
            let Some(form) = input.settled().filter(|_| reads >> at & 1 != 0) else {
                continue;
            };
            let form = u32::from(form);
            u |= (form & 1) << at | (form >> 1 & 1) << (at + 16);
            s |= (form >> 2 & 1) << at | (form >> 3 & 1) << (at + 16);
        }
        (u, s)
    }
}

impl Input {
    /// The form that is not the declared one, None: it is that, not known, or not always the same.
    fn settled(&self) -> Option<Form> {
        (self.shaders >= SHADERS && self.form != MIXED && self.form != 0).then_some(self.form)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BONES: u32 = 1 << 6;

    #[test]
    fn what_four_shaders_are_given_the_next_one_is_expected_to_be() {
        let mut h = VertexHabit::default();
        for shader in 1..4 {
            assert!(!h.drawn(shader, 0x47, BONES, 0));
            assert!(!h.drawn(shader, 0x47, BONES, 0), "the same again");
        }
        assert_eq!(h.of(0x47), (0, 0), "three are not enough");
        assert!(h.drawn(4, 0x47, BONES, 0));
        assert_eq!(h.of(0x47), (BONES, 0));
        assert_eq!(h.of(0x07), (0, 0), "a shader without that input");
        assert!(!h.drawn(5, 0x47, BONES, 0), "nothing new");
    }

    #[test]
    fn an_input_that_is_given_both_ways_says_nothing() {
        let mut h = VertexHabit::default();
        for shader in 1..=4 {
            h.drawn(shader, 0x41, BONES | 1, 0);
        }
        assert_eq!(h.of(0x41), (0x41, 0));
        assert!(h.drawn(9, 0x41, 1, 0), "a shader that is given floats there");
        assert_eq!(h.of(0x41), (1, 0), "the other input stays");
        for shader in 10..20 {
            assert!(!h.drawn(shader, 0x40, BONES, 0));
        }
        assert_eq!(h.of(0x41), (1, 0));
    }

    #[test]
    fn signed_and_converted_inputs_keep_their_marks() {
        let mut h = VertexHabit::default();
        for shader in 1..=4 {
            h.drawn(shader, 0b11, 1 | 1 << 16, 2);
        }
        assert_eq!(h.of(0b11), (1 | 1 << 16, 2));
    }
}

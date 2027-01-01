//! What the lists of the file say of the receiver of one of wifi 7.

use crate::card::{Card, Done};
use crate::link::Link;

impl<L: Link> Card<L> {
    /// How much each step of the receiver errs.
    pub fn take_errors_seven(&mut self, list: &[(u32, u32)]) -> Done<L> {
        const PAUSES: core::ops::RangeInclusive<u32> = 0xF9..=0xFE;
        /// Some of the lines are not of this, but registers.
        const REGISTER: usize = 15;
        const PLACE: u32 = 0xF_FFFF;
        let radios = usize::from(self.chip.rf_path_num);
        for &(at, value) in list {
            let [kind, place, band, of] = at.to_le_bytes().map(usize::from);
            let (radio, width) = (place & 0xF, place >> 4);
            let gains = &mut self.bb_gain.be;
            let is_known = band < gains.lna_gain.len() && width < gains.lna_gain[0].len();
            if !is_known || radio >= radios || PAUSES.contains(&at) {
                continue;
            }
            if of == REGISTER {
                self.bb_write(at & PLACE, value)?;
                continue;
            }
            let (start, whole) = (kind & 0xF, kind >> 4);
            let place: &mut [i8] = match (of, kind) {
                (0, 0) => &mut gains.lna_gain[band][width][radio][..4],
                (0, 1) => &mut gains.lna_gain[band][width][radio][4..],
                (0, 2) => &mut gains.tia_gain[band][width][radio],
                (1, _) => match (whole, start) {
                    (0, _) => &mut gains.rpl_ofst_20[band][radio],
                    (1, _) => &mut gains.rpl_ofst_40[band][radio],
                    (2, _) => &mut gains.rpl_ofst_80[band][radio],
                    (3, 0) => &mut gains.rpl_ofst_160[band][radio][..4],
                    (3, _) => &mut gains.rpl_ofst_160[band][radio][4..],
                    _ => continue,
                },
                (3, 0) => &mut gains.lna_op1db[band][width][radio][..4],
                (3, 1) => &mut gains.lna_op1db[band][width][radio][4..],
                (3, 2) => &mut gains.tia_lna_op1db[band][width][radio][..4],
                (3, 3) => &mut gains.tia_lna_op1db[band][width][radio][4..],
                _ => continue,
            };
            for (one, byte) in place.iter_mut().zip(value.to_le_bytes()) {
                *one = byte as i8;
            }
        }
        Ok(())
    }
}

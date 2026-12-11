//! Prize pool maths. Pure integer arithmetic; coins are never created.

use crate::error::Error;
use crate::money::Coins;

/// Top-place weights in percent of the distributable pool.
pub const DEFAULT_WEIGHTS: [u32; 3] = [50, 30, 20];

/// How a pool is divided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    /// House cut: destroyed (the coin sink).
    pub cut: Coins,
    /// Prize per paid place, best first.
    pub prizes: Vec<Coins>,
    /// Integer-division remainder: also destroyed.
    pub remainder: Coins,
}

impl Split {
    /// Everything accounted for: `cut + prizes + remainder`.
    ///
    /// # Errors
    /// [`Error::Overflow`] if the parts do not fit.
    pub fn total(&self) -> Result<Coins, Error> {
        let mut t = self.cut.checked_add(self.remainder)?;
        for p in &self.prizes {
            t = t.checked_add(*p)?;
        }
        Ok(t)
    }
}

/// Split `pool` into a cut (`cut_bp` basis points, rounded down) and prizes for
/// `paid_places` places with the given weights (renormalised over the places paid).
///
/// # Errors
/// [`Error::BadRequest`] for an invalid cut or empty weights, [`Error::Overflow`].
pub fn split_pool(
    pool: Coins,
    cut_bp: u32,
    weights: &[u32],
    paid_places: usize,
) -> Result<Split, Error> {
    if cut_bp > 10_000 || pool.0 < 0 {
        return Err(Error::BadRequest("cut"));
    }
    let places = paid_places.min(weights.len());
    let used = &weights[..places];
    let sum_w: i128 = used.iter().map(|w| i128::from(*w)).sum();
    let cut = i128::from(pool.0) * i128::from(cut_bp) / 10_000;
    let distributable = i128::from(pool.0) - cut;
    if sum_w == 0 {
        // Nobody to pay: everything but the cut is the remainder (callers refund instead).
        return Ok(Split {
            cut: Coins(i64::try_from(cut).map_err(|_| Error::Overflow)?),
            prizes: Vec::new(),
            remainder: Coins(i64::try_from(distributable).map_err(|_| Error::Overflow)?),
        });
    }
    let mut prizes = Vec::with_capacity(places);
    let mut paid = 0i128;
    for w in used {
        let amount = distributable * i128::from(*w) / sum_w;
        paid += amount;
        prizes.push(Coins(i64::try_from(amount).map_err(|_| Error::Overflow)?));
    }
    Ok(Split {
        cut: Coins(i64::try_from(cut).map_err(|_| Error::Overflow)?),
        prizes,
        remainder: Coins(i64::try_from(distributable - paid).map_err(|_| Error::Overflow)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payouts_plus_cut_equal_pool_for_many_shapes() {
        for pool in [0, 1, 7, 100, 3_333, 15_000, 99_999, 1_000_003] {
            for cut_bp in [0, 1, 500, 1_000, 2_500, 10_000] {
                for places in 0..=4 {
                    let s = split_pool(Coins(pool), cut_bp, &DEFAULT_WEIGHTS, places).unwrap();
                    assert_eq!(s.total().unwrap(), Coins(pool), "{pool} {cut_bp} {places}");
                    assert!(s.prizes.iter().all(|p| p.0 >= 0));
                }
            }
        }
    }

    #[test]
    fn typical_three_player_pool() {
        // 3 x 50 coins, 10 % cut: 15 coins sunk, 135 split 50/30/20.
        let s = split_pool(Coins::whole(150), 1_000, &DEFAULT_WEIGHTS, 3).unwrap();
        assert_eq!(s.cut, Coins::whole(15));
        assert_eq!(s.prizes, vec![Coins(6_750), Coins(4_050), Coins(2_700)]);
        assert_eq!(s.remainder, Coins::ZERO);
    }

    #[test]
    fn fewer_places_renormalise() {
        let s = split_pool(Coins::whole(100), 0, &DEFAULT_WEIGHTS, 2).unwrap();
        assert_eq!(s.prizes, vec![Coins(6_250), Coins(3_750)]);
    }
}

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Die {
    D4,
    D6,
    D8,
    D10,
    D12,
    D20,
    D100,
}

impl Die {
    pub const fn sides(self) -> u16 {
        match self {
            Die::D4 => 4,
            Die::D6 => 6,
            Die::D8 => 8,
            Die::D10 => 10,
            Die::D12 => 12,
            Die::D20 => 20,
            Die::D100 => 100,
        }
    }

    pub fn from_sides(sides: u16) -> Option<Self> {
        match sides {
            4 => Some(Die::D4),
            6 => Some(Die::D6),
            8 => Some(Die::D8),
            10 => Some(Die::D10),
            12 => Some(Die::D12),
            20 => Some(Die::D20),
            100 => Some(Die::D100),
            _ => None,
        }
    }

    /// 5e SRD fixed average roll on level-up (half die + 1).
    pub const fn fixed_level_up_average(self) -> u16 {
        (self.sides() / 2) + 1
    }
}

impl fmt::Display for Die {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "d{}", self.sides())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RollMode {
    #[default]
    Normal,
    Advantage,
    Disadvantage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiceExpr {
    pub count: u8,
    pub die: Die,
    pub modifier: i16,
}

impl DiceExpr {
    pub const fn new(count: u8, die: Die, modifier: i16) -> Self {
        Self {
            count,
            die,
            modifier,
        }
    }
}

impl fmt::Display for DiceExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.count, self.die)?;
        if self.modifier > 0 {
            write!(f, "+{}", self.modifier)?;
        } else if self.modifier < 0 {
            write!(f, "{}", self.modifier)?;
        }
        Ok(())
    }
}

impl FromStr for DiceExpr {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let cleaned: String = s
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();

        let (count_str, rest) = cleaned
            .split_once('d')
            .ok_or_else(|| CoreError::InvalidDiceExpression(s.to_string()))?;

        let count: u8 = if count_str.is_empty() {
            1
        } else {
            count_str
                .parse()
                .map_err(|_| CoreError::InvalidDiceExpression(s.to_string()))?
        };
        if count == 0 {
            return Err(CoreError::InvalidDiceExpression(s.to_string()));
        }

        let (sides_str, modifier) = if let Some((left, right)) = rest.split_once('+') {
            let m: i16 = right
                .parse()
                .map_err(|_| CoreError::InvalidDiceExpression(s.to_string()))?;
            (left, m)
        } else if let Some((left, right)) = rest.split_once('-') {
            let m: i16 = right
                .parse()
                .map_err(|_| CoreError::InvalidDiceExpression(s.to_string()))?;
            (left, -m)
        } else {
            (rest, 0)
        };

        let sides: u16 = sides_str
            .parse()
            .map_err(|_| CoreError::InvalidDiceExpression(s.to_string()))?;
        let die = Die::from_sides(sides)
            .ok_or_else(|| CoreError::InvalidDiceExpression(s.to_string()))?;

        Ok(Self {
            count,
            die,
            modifier,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollOutcome {
    pub expr: String,
    pub rolls: Vec<u16>,
    pub kept: Vec<u16>,
    pub dropped: Vec<u16>,
    pub modifier: i16,
    pub total: i32,
    pub is_nat_20: bool,
    pub is_nat_1: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub roll: RollOutcome,
    pub dc: u8,
    pub success: bool,
    pub critical_success: bool,
    pub critical_failure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolledAbilitySet {
    pub scores: [u8; 6],
    pub breakdowns: [[u8; 4]; 6],
}

#[derive(Debug, Clone)]
pub struct DiceRoller {
    rng: StdRng,
}

impl DiceRoller {
    pub fn from_seed(seed: u64) -> Self {
        Self {
            rng: StdRng::seed_from_u64(seed),
        }
    }

    pub fn new_random() -> Self {
        Self {
            rng: StdRng::from_entropy(),
        }
    }

    pub fn roll_die(&mut self, die: Die) -> u16 {
        self.rng.gen_range(1..=die.sides())
    }

    pub fn roll_expr(&mut self, expr: DiceExpr) -> RollOutcome {
        let mut rolls = Vec::with_capacity(expr.count as usize);
        let mut sum: i32 = 0;
        for _ in 0..expr.count {
            let v = self.roll_die(expr.die);
            rolls.push(v);
            sum += v as i32;
        }
        let is_single_d20 = expr.count == 1 && expr.die == Die::D20;
        let kept = rolls.clone();
        RollOutcome {
            expr: expr.to_string(),
            rolls,
            kept,
            dropped: Vec::new(),
            modifier: expr.modifier,
            total: sum + expr.modifier as i32,
            is_nat_20: is_single_d20 && sum == 20,
            is_nat_1: is_single_d20 && sum == 1,
        }
    }

    pub fn roll_d20(&mut self, modifier: i16, mode: RollMode) -> RollOutcome {
        match mode {
            RollMode::Normal => {
                let r = self.roll_die(Die::D20);
                RollOutcome {
                    expr: DiceExpr::new(1, Die::D20, modifier).to_string(),
                    rolls: vec![r],
                    kept: vec![r],
                    dropped: Vec::new(),
                    modifier,
                    total: r as i32 + modifier as i32,
                    is_nat_20: r == 20,
                    is_nat_1: r == 1,
                }
            }
            RollMode::Advantage | RollMode::Disadvantage => {
                let a = self.roll_die(Die::D20);
                let b = self.roll_die(Die::D20);
                let (kept, dropped) = if matches!(mode, RollMode::Advantage) {
                    if a >= b { (a, b) } else { (b, a) }
                } else if a <= b {
                    (a, b)
                } else {
                    (b, a)
                };
                RollOutcome {
                    expr: DiceExpr::new(1, Die::D20, modifier).to_string(),
                    rolls: vec![a, b],
                    kept: vec![kept],
                    dropped: vec![dropped],
                    modifier,
                    total: kept as i32 + modifier as i32,
                    is_nat_20: kept == 20,
                    is_nat_1: kept == 1,
                }
            }
        }
    }

    pub fn ability_check(&mut self, modifier: i16, dc: u8, mode: RollMode) -> CheckResult {
        let roll = self.roll_d20(modifier, mode);
        let success = roll.total >= dc as i32;
        CheckResult {
            critical_success: roll.is_nat_20,
            critical_failure: roll.is_nat_1,
            roll,
            dc,
            success,
        }
    }

    /// Rolls 6 ability scores using 5e SRD 4d6-drop-lowest.
    pub fn roll_4d6_drop_lowest(&mut self) -> RolledAbilitySet {
        let mut scores = [0u8; 6];
        let mut breakdowns = [[0u8; 4]; 6];
        for i in 0..6 {
            let mut dice = [
                self.roll_die(Die::D6) as u8,
                self.roll_die(Die::D6) as u8,
                self.roll_die(Die::D6) as u8,
                self.roll_die(Die::D6) as u8,
            ];
            dice.sort_unstable();
            breakdowns[i] = dice;
            scores[i] = dice[1] + dice[2] + dice[3];
        }
        RolledAbilitySet { scores, breakdowns }
    }
}

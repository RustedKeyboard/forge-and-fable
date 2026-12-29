use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Embedded pre-seeded persona catalog (`crates/rpg-core/assets/personas.json`).
pub const EMBEDDED_PERSONAS_JSON: &str = include_str!("../assets/personas.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verbosity {
    Concise,
    Balanced,
    Detailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lethality {
    Forgiving,
    Balanced,
    Brutal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pacing {
    PlotDriven,
    Reactive,
    Sandbox,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmPersona {
    pub id: String,
    pub name: String,
    pub style_prompt: String,
    pub verbosity: Verbosity,
    pub lethality: Lethality,
    pub humor: u8,
    pub pacing: Pacing,
    pub narration_rules: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonaSliders {
    pub verbosity: Option<Verbosity>,
    pub lethality: Option<Lethality>,
    pub humor: Option<u8>,
    pub pacing: Option<Pacing>,
}

impl DmPersona {
    pub fn apply_sliders(&mut self, sliders: PersonaSliders) {
        if let Some(v) = sliders.verbosity {
            self.verbosity = v;
        }
        if let Some(l) = sliders.lethality {
            self.lethality = l;
        }
        if let Some(h) = sliders.humor {
            self.humor = h.min(10);
        }
        if let Some(p) = sliders.pacing {
            self.pacing = p;
        }
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        if self.id.trim().is_empty() {
            return Err(CoreError::InvalidPersona("persona id cannot be empty".into()));
        }
        if self.name.trim().is_empty() {
            return Err(CoreError::InvalidPersona("persona name cannot be empty".into()));
        }
        if self.style_prompt.trim().is_empty() {
            return Err(CoreError::InvalidPersona(
                "persona style_prompt cannot be empty".into(),
            ));
        }
        if self.humor > 10 {
            return Err(CoreError::InvalidPersona(format!(
                "persona humor {} exceeds maximum 10",
                self.humor
            )));
        }
        Ok(())
    }
}

pub fn load_default_personas() -> Result<Vec<DmPersona>, CoreError> {
    let personas: Vec<DmPersona> = serde_json::from_str(EMBEDDED_PERSONAS_JSON)
        .map_err(|e| CoreError::PersonaLoadError(e.to_string()))?;
    for persona in &personas {
        persona.validate()?;
    }
    Ok(personas)
}

pub fn default_persona() -> DmPersona {
    load_default_personas()
        .expect("embedded personas.json must be valid")
        .into_iter()
        .find(|p| p.id == "classic_chronicler")
        .expect("embedded personas.json must contain classic_chronicler")
}

pub fn find_persona(id: &str) -> Result<DmPersona, CoreError> {
    load_default_personas()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| CoreError::PersonaNotFound(id.to_string()))
}

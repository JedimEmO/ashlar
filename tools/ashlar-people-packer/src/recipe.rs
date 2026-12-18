//! A role draws a cast once. Keep the actual choices so the cast can outlive
//! the role, the dice and the order in which the work was commissioned.
use super::CastAsk;
use anyhow::{Context, Result, ensure};
use ashlar_people::BodyPack;
use ashlar_people_cast::{CastPerson, RoleTable};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Recipe {
    version: u32,
    pack: String,
    pub(super) people: Vec<Named>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Named {
    pub(super) name: String,
    pub(super) cast: CastPerson,
}

pub(super) fn resolve(ask: &CastAsk, pack: &BodyPack) -> Result<Recipe> {
    let recipe = if let Some(input) = &ask.recipe {
        let bytes = fs::read(input).with_context(|| format!("reading {}", input.display()))?;
        read(&bytes).with_context(|| format!("checking {}", input.display()))?
    } else {
        let path = ask.roles.as_ref().context("supply --roles or --recipe")?;
        let text = fs::read_to_string(path)
            .with_context(|| format!("reading the roles {}", path.display()))?;
        let table: RoleTable = ron::from_str(&text)
            .with_context(|| format!("parsing the roles {}", path.display()))?;
        for role in table.roles.values() {
            role.check(pack)?;
        }
        draw(pack, &table, &ask.people)?
    };
    recipe.check(pack)?;
    Ok(recipe)
}

fn draw(pack: &BodyPack, table: &RoleTable, args: &[String]) -> Result<Recipe> {
    let mut people = Vec::with_capacity(args.len());
    for arg in args {
        let (name, role, seed) = arg
            .split_once('=')
            .and_then(|(name, cast)| {
                let (role, seed) = cast.rsplit_once(':')?;
                Some((name.trim(), role.trim(), seed.trim().parse::<u64>().ok()?))
            })
            .with_context(|| {
                format!("the person `{arg}` is not NAME=ROLE:SEED, with a whole number for a seed")
            })?;
        people.push(Named {
            name: name.to_owned(),
            cast: table.cast_on(seed, role, pack)?,
        });
    }
    Ok(Recipe {
        version: 1,
        pack: pack.name.clone(),
        people,
    })
}

fn read(bytes: &[u8]) -> Result<Recipe> {
    let original: serde_json::Value = serde_json::from_slice(bytes)?;
    ensure!(
        original.get("version").and_then(serde_json::Value::as_u64) == Some(1),
        "expected cast recipe version 1"
    );
    let recipe: Recipe = serde_json::from_slice(bytes)?;
    // Some library types allow extra fields. A misspelled setting in an
    // authored file should fail here, before it silently reverts to a default.
    known_fields(&original, &serde_json::to_value(&recipe)?, "cast")?;
    Ok(recipe)
}

fn known_fields(input: &serde_json::Value, output: &serde_json::Value, path: &str) -> Result<()> {
    use serde_json::Value;
    match (input, output) {
        (Value::Object(given), Value::Object(saved)) => {
            for (key, value) in given {
                // A default empty map or null may disappear when saved.
                if let Some(other) = saved.get(key) {
                    known_fields(value, other, &format!("{path}.{key}"))?;
                } else {
                    ensure!(
                        value.is_null()
                            || value.as_object().is_some_and(serde_json::Map::is_empty)
                            || value.as_array().is_some_and(Vec::is_empty),
                        "unused field {path}.{key}"
                    );
                }
            }
        }
        (Value::Array(given), Value::Array(saved)) => {
            for (i, (a, b)) in given.iter().zip(saved).enumerate() {
                known_fields(a, b, &format!("{path}[{i}]"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

impl Recipe {
    pub(super) fn save(&self, path: &Path) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        let mut file = File::create_new(path)
            .with_context(|| format!("creating a new recipe at {}", path.display()))?;
        file.write_all(&bytes)?;
        Ok(())
    }

    fn check(&self, pack: &BodyPack) -> Result<()> {
        ensure!(
            self.pack == pack.name,
            "recipe asks for pack `{}`, got `{}`",
            self.pack,
            pack.name
        );
        ensure!(
            !self.people.is_empty(),
            "nobody to cook: name each person with --person NAME=ROLE:SEED"
        );
        let mut seen = BTreeSet::new();
        for Named { name, cast } in &self.people {
            ensure!(
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
                "unsafe person file name `{name}`"
            );
            ensure!(
                seen.insert(name.to_ascii_lowercase()),
                "duplicate name `{name}`"
            );
            check_person(pack, cast).with_context(|| format!("checking `{name}`"))?;
        }
        Ok(())
    }
}

fn check_person(pack: &BodyPack, cast: &CastPerson) -> Result<()> {
    for (name, value) in &cast.spec.sliders {
        let slider = pack
            .sliders
            .iter()
            .find(|slider| slider.name == *name)
            .with_context(|| format!("no slider named `{name}`"))?;
        ensure!(
            (slider.min..=slider.max).contains(value),
            "slider `{name}` is {value}, expected {} to {}",
            slider.min,
            slider.max
        );
    }
    for (name, value) in &cast.spec.sculpt_overrides {
        ensure!(
            pack.morphs.iter().any(|shape| shape.name == *name),
            "no shape named `{name}`"
        );
        ensure!(
            (-1.0..=1.0).contains(value),
            "shape `{name}` is outside -1 to 1"
        );
    }
    pack.check_dyes(&cast.spec.dyes)?;
    let mut slots = BTreeSet::new();
    for name in &cast.wears {
        let part = pack
            .part(name)
            .with_context(|| format!("no part named `{name}`"))?;
        ensure!(
            slots.insert(&part.slot),
            "more than one part worn in `{}`",
            part.slot
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar_people::build_synthetic_pack;
    use ashlar_people_cast::RoleProfile;

    fn cast(args: &[&str]) -> (BodyPack, Recipe) {
        let pack = build_synthetic_pack();
        let mut roles = RoleTable::default();
        roles.insert(RoleProfile::default());
        let args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        let recipe = draw(&pack, &roles, &args).expect("draw from the test role");
        (pack, recipe)
    }

    #[test]
    fn recording_keeps_every_choice_and_the_order_of_the_cast() {
        let (pack, original) = cast(&["b=person:18446744073709551615", "a=person:4"]);
        let bytes = serde_json::to_vec(&original).expect("write recipe");
        let saved = read(&bytes).expect("read recipe without the role table");
        saved.check(&pack).expect("same pack");
        assert_eq!(saved.people[0].cast.spec.seed, u64::MAX);
        for (old, new) in original.people.iter().zip(&saved.people) {
            assert_eq!(old.name, new.name);
            assert_eq!(old.cast, new.cast);
        }
    }

    #[test]
    fn edits_cannot_silently_drop_an_unknown_feature() {
        let (pack, mut recipe) = cast(&["model=person:7"]);
        let mut json = serde_json::to_value(&recipe).expect("write recipe");
        let rejected =
            |v: &serde_json::Value| read(&serde_json::to_vec(v).expect("write edit")).is_err();
        json["version"] = 2.into();
        assert!(rejected(&json));
        json["version"] = 1.into();
        json["people"][0]["cast"]["spec"]["phenotype"]["agge"] = 67.into();
        assert!(rejected(&json));
        recipe.people[0]
            .cast
            .spec
            .sliders
            .insert("missing".into(), 0.25);
        assert!(recipe.check(&pack).is_err());
        recipe.people[0].cast.spec.sliders.clear();
        recipe.people[0].cast.wears.push("missing".into());
        assert!(recipe.check(&pack).is_err());
        recipe.people[0].cast.wears.clear();
        recipe.pack = "missing".into();
        assert!(recipe.check(&pack).is_err());
    }

    #[test]
    fn the_whole_cast_is_checked_before_writing_a_person() {
        for invalid in ["/tmp/end", "../end", "", "first", "First", "head.ext"] {
            let (pack, bad) = cast(&["first=person:1", &format!("{invalid}=person:2")]);
            assert!(bad.check(&pack).is_err(), "{invalid}");
        }
    }
}

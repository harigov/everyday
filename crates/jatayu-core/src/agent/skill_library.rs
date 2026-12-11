//! Ready-made skills that ship with the app.
//!
//! Each is a Markdown file in `crates/jatayu-core/skills/`, compiled in with
//! `include_str!`: a front matter block with the skill's `name` and
//! `description`, then the instructions themselves. Nothing here reaches a
//! prompt by itself. A person adds one from Settings, which copies it into an
//! ordinary [`Skill`] record -- theirs from then on, to edit, switch off or
//! delete like any other. The copy carries the file's slug in
//! [`Skill::from_library`], which is how it is found again -- not its name,
//! which the person may change and a later release may too. A skill the
//! person wrote by hand under a shipped skill's name is theirs: it is never
//! taken for the shipped one or written over, and the shipped one is not
//! added beside it (two skills of one name would leave `read_skill` unable
//! to tell them apart).
//!
//! Where a file adapts a published prompt, the source and its licence are in
//! `skills/README.md` and the repository's `THIRD-PARTY-NOTICES.md`, not in
//! the file: everything after the front matter is read to the model, and a
//! credit line there would be paid for on every turn that loads it.

use std::sync::LazyLock;

use super::Skill;

/// One ready-made skill, as shipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySkill {
    /// The file's stem -- `decision-making` -- which is how Settings asks
    /// for one. Stable across releases even if the display name changes.
    pub slug: &'static str,
    pub name: String,
    pub description: String,
    pub instructions: String,
}

/// Every shipped file, by slug. Adding a skill is a new file plus a line
/// here; the tests below hold each one to [`Skill::validate`].
const FILES: &[(&str, &str)] = &[
    ("socratic-tutor", include_str!("../../skills/socratic-tutor.md")),
    ("decision-making", include_str!("../../skills/decision-making.md")),
    ("meal-planning", include_str!("../../skills/meal-planning.md")),
    ("exercise-coaching", include_str!("../../skills/exercise-coaching.md")),
    ("reading-goals", include_str!("../../skills/reading-goals.md")),
    ("family-time", include_str!("../../skills/family-time.md")),
];

/// The files, parsed once. One that does not parse is left out and logged
/// rather than panicking a running service -- the tests below are what keep
/// that from happening.
static LIBRARY: LazyLock<Vec<LibrarySkill>> = LazyLock::new(|| {
    FILES
        .iter()
        .filter_map(|(slug, text)| {
            parse(slug, text)
                .inspect_err(|e| tracing::error!("ready-made skill skills/{slug}.md: {e}"))
                .ok()
        })
        .collect()
});

/// Every ready-made skill, in the order Settings lists them.
pub fn library() -> &'static [LibrarySkill] {
    &LIBRARY
}

/// The ready-made skill with this slug, if there is one.
pub fn find(slug: &str) -> Option<&'static LibrarySkill> {
    library().iter().find(|s| s.slug == slug)
}

/// Whether two skill names are the same name, as the assistant's skill tools
/// judge it: case and surrounding whitespace aside, in any script.
pub fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl LibrarySkill {
    /// A new record holding this skill's text, switched on, marked as
    /// added from it.
    pub fn to_skill(&self) -> Skill {
        let mut skill = Skill::new(self.name.clone());
        skill.from_library = Some(self.slug.to_string());
        self.apply_to(&mut skill);
        skill
    }

    /// Put this skill's shipped text into `skill`, keeping its id, its
    /// switch and when it was made.
    pub fn apply_to(&self, skill: &mut Skill) {
        skill.name = self.name.clone();
        skill.description = self.description.clone();
        skill.instructions = self.instructions.clone();
    }

    /// The person's skill that was added from this one, if they have it.
    pub fn added<'a>(&self, skills: &'a [Skill]) -> Option<&'a Skill> {
        skills.iter().find(|s| s.from_library.as_deref() == Some(self.slug))
    }

    /// A skill of the person's own -- not added from this one -- already
    /// going by this one's name, which adding this one would collide with.
    pub fn name_taken_by<'a>(&self, skills: &'a [Skill]) -> Option<&'a Skill> {
        skills.iter().find(|s| {
            s.from_library.as_deref() != Some(self.slug) && same_name(&s.name, &self.name)
        })
    }

    /// Whether `skill` still says exactly what this one ships with.
    pub fn unchanged(&self, skill: &Skill) -> bool {
        skill.description == self.description && skill.instructions == self.instructions
    }
}

fn parse(slug: &'static str, text: &str) -> Result<LibrarySkill, String> {
    // A checkout with `core.autocrlf` (Windows) compiles CRLF in.
    let text = text.replace("\r\n", "\n");
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let rest = text.strip_prefix("---\n").ok_or("must open with a `---` front matter line")?;
    let (head, body) =
        rest.split_once("\n---\n").ok_or("front matter must close with a `---` line")?;
    let mut name = None;
    let mut description = None;
    for line in head.lines().filter(|l| !l.trim().is_empty()) {
        let (key, value) =
            line.split_once(':').ok_or_else(|| format!("not `key: value`: {line}"))?;
        let value = value.trim().to_string();
        match key.trim() {
            "name" => name = Some(value),
            "description" => description = Some(value),
            other => return Err(format!("unknown front matter key `{other}`")),
        }
    }
    Ok(LibrarySkill {
        slug,
        name: name.ok_or("front matter has no `name`")?,
        description: description.ok_or("front matter has no `description`")?,
        instructions: body.trim().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_skill_parses_and_is_a_valid_skill() {
        for s in library() {
            s.to_skill().validate().unwrap_or_else(|e| panic!("skills/{}.md: {e}", s.slug));
        }
    }

    #[test]
    fn slugs_and_names_are_unique() {
        let all = library();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a.slug, b.slug);
                assert!(!same_name(&a.name, &b.name), "two skills are called {}", a.name);
            }
        }
    }

    #[test]
    fn every_file_in_the_folder_is_listed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("skills");
        let mut on_disk: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| {
                let p = e.unwrap().path();
                let stem = p.file_stem()?.to_str()?.to_string();
                (p.extension()? == "md" && stem != "README").then_some(stem)
            })
            .collect();
        on_disk.sort();
        let mut listed: Vec<String> = FILES.iter().map(|(s, _)| s.to_string()).collect();
        listed.sort();
        assert_eq!(on_disk, listed, "add the new file to FILES");
    }

    #[test]
    fn front_matter_is_read_and_the_body_is_the_instructions() {
        let s = parse(
            "x",
            "---\nname: Plan a trip\ndescription: Use when asked.\n---\n\n# Steps\n1. Go.\n",
        )
        .unwrap();
        assert_eq!(s.name, "Plan a trip");
        assert_eq!(s.description, "Use when asked.");
        assert_eq!(s.instructions, "# Steps\n1. Go.");
    }

    #[test]
    fn windows_line_endings_read_the_same() {
        let unix = parse("x", "---\nname: a\ndescription: b\n---\n\nline one\nline two\n").unwrap();
        let crlf =
            parse("x", "---\r\nname: a\r\ndescription: b\r\n---\r\n\r\nline one\r\nline two\r\n")
                .unwrap();
        assert_eq!(unix, crlf);
    }

    #[test]
    fn a_file_without_front_matter_or_with_an_unknown_key_is_refused() {
        assert!(parse("x", "# Steps").is_err());
        assert!(parse("x", "---\nname: a\ndescription: b\nversion: 2\n---\nbody").is_err());
        assert!(parse("x", "---\nname: a\n---\nbody").is_err());
    }

    #[test]
    fn a_copy_is_found_by_its_slug_even_renamed_and_edits_are_noticed() {
        let shipped = &library()[0];
        let mut mine = shipped.to_skill();
        mine.name = "My own name for it".into();
        let mine = [mine];
        let found = shipped.added(&mine).expect("found by slug");
        assert!(shipped.unchanged(found));
        assert!(shipped.name_taken_by(&mine).is_none());
        let mut edited = found.clone();
        edited.instructions.push_str("\nOne more step.");
        assert!(!shipped.unchanged(&edited));
    }

    #[test]
    fn a_hand_written_skill_of_the_same_name_is_not_a_copy_but_takes_the_name() {
        let shipped = &library()[0];
        let mine = [Skill {
            description: "Mine.".into(),
            instructions: "My own process.".into(),
            ..Skill::new(format!("  {}  ", shipped.name.to_uppercase()))
        }];
        assert!(shipped.added(&mine).is_none());
        assert!(shipped.name_taken_by(&mine).is_some());
    }

    #[test]
    fn names_compare_in_any_script() {
        assert!(same_name(" Équipe ", "équipe"));
        assert!(!same_name("Plan a trip", "Plan a trip home"));
    }
}

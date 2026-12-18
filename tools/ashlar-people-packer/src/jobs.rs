//! The fitting and map jobs for one person. Keep a single writer and the
//! same output order regardless of the number of workers.

use super::{PersonAsk, cooked_head};
use anyhow::{Context, Result};
use ashlar_people::cooked::{CookedBody, CookedDrawn, CookedGarment, CookedHead, CookedImage};
use ashlar_people_bake::{ImportedClip, PeopleWorkshop};
use std::{collections::BTreeSet, fs, path::Path};

pub(super) struct Fitting {
    pub head: Option<CookedHead>,
    pub body: CookedBody,
    pub pieces: Vec<CookedGarment>,
    pub clothes: Option<Vec<CookedGarment>>,
}

pub(super) fn fit(
    workshop: &PeopleWorkshop,
    person: &PersonAsk<'_>,
    imported: &[ImportedClip],
    jobs: u8,
) -> Result<Fitting> {
    let PersonAsk {
        spec,
        worn,
        parts,
        garb,
        ..
    } = *person;
    let under = person.head.unwrap_or(spec);
    // Each piece is fitted independently to the same immutable pack. Only
    // the calling thread publishes files, always in recipe order.
    let ((head, body), (pieces, clothes)) = together(
        jobs >= 2,
        || {
            together(
                jobs >= 4,
                || cooked_head(workshop, person),
                || workshop.cook_body_wearing(spec, worn, &[], imported),
            )
        },
        || {
            together(
                jobs >= 3,
                || workshop.cook_parts_under(spec, under, parts),
                || garb.map(|g| workshop.cook_garments(spec, g)).transpose(),
            )
        },
    );

    Ok(Fitting {
        head: head?,
        body: body?,
        pieces: pieces?,
        clothes: clothes?,
    })
}

/// Both calls borrow the workshop. Join on this stack before reporting any
/// error so a failed cook never leaves a background writer behind.
fn together<A: Send, B>(
    parallel: bool,
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce() -> B,
) -> (A, B) {
    if !parallel {
        return (a(), b());
    }
    std::thread::scope(|scope| {
        let left = scope.spawn(a);
        let right = b();
        (
            left.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
            right,
        )
    })
}

/// A map smaller than this stays in the file that draws with it: a file of its own
/// would cost more to open than it saves.
const SHARED_MAP_BYTES: usize = 64 * 1024;

/// Takes the larger maps out of `drawn` and writes each into `dir` under the name of its
/// content, where no file of that name is there yet: the people of one pack then hold
/// its maps once. Returns how many maps were taken out and how many files were written.
pub(super) fn share_maps(drawn: &mut CookedDrawn, dir: &Path, jobs: u8) -> Result<(usize, usize)> {
    let taken = drawn.share_maps(SHARED_MAP_BYTES);
    let mut pending = BTreeSet::new();
    let maps: Vec<_> = taken
        .iter()
        .filter(|(name, _)| pending.insert(name) && !dir.join(name).exists())
        .collect();
    for batch in maps.chunks(usize::from(jobs)) {
        for ((name, _), frame) in batch.iter().zip(encode(batch)?) {
            let path = dir.join(name);
            fs::write(&path, frame).with_context(|| format!("writing {}", path.display()))?;
        }
    }
    Ok((taken.len(), maps.len()))
}

// One Zstandard frame per map. At most four frames are live at a time.
fn encode(batch: &[&(String, CookedImage)]) -> Result<Vec<Vec<u8>>> {
    match batch {
        [] => Ok(Vec::new()),
        [(_, image)] => Ok(vec![image.to_map_bytes()?]),
        _ => {
            let (a, b) = batch.split_at(batch.len() / 2);
            let (left, right) = together(true, || encode(a), || encode(b));
            let mut frames = left?;
            frames.extend(right?);
            Ok(frames)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar_people::cooked::MapEncoding;
    #[test]
    fn batching_keeps_the_map_bytes_and_writes_a_repeated_texture_once() -> Result<()> {
        let root = std::env::temp_dir().join(format!(
            "ashlar-map-jobs-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&root)?;
        let image = |c| CookedImage {
            width: 128,
            height: 128,
            srgb: true,
            mip_levels: 1,
            encoding: MapEncoding::Rgba8,
            data: vec![c; 128 * 128 * 4],
            repeat_u: true,
            repeat_v: true,
            filtered: true,
            anisotropy: 1,
            shared: None,
        };
        let sample = CookedDrawn {
            images: [2, 1, 1, 3, 4, 5, 2].map(image).to_vec(),
            ..CookedDrawn::default()
        };
        let mut expected: Option<(CookedDrawn, Vec<Vec<u8>>)> = None;
        for jobs in 1..=4 {
            let dir = root.join(jobs.to_string());
            fs::create_dir(&dir)?;
            let mut batch = sample.clone();
            assert_eq!(share_maps(&mut batch, &dir, jobs)?, (7, 5));
            assert_eq!(share_maps(&mut sample.clone(), &dir, jobs)?, (7, 0));
            let mut bytes = Vec::new();
            for map in &batch.images {
                let name = map.shared.as_ref().context("shared map")?;
                bytes.push(fs::read(dir.join(name))?);
            }
            if let Some((first, files)) = &expected {
                assert_eq!(&batch, first);
                assert_eq!(bytes.len(), files.len());
                for (map, reference) in bytes.iter().zip(files) {
                    assert_eq!(map.iter().zip(reference).position(|(a, b)| a != b), None);
                    assert_eq!(map.len(), reference.len());
                }
            } else {
                expected = Some((batch, bytes));
            }
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }
}

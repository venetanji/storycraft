//! Run as an example of the pinned FilmCraft interchange crate.
use filmcraft_interchange::{import, Format};
use filmcraft_project::MediaRef;
use filmcraft_time::FrameRate;
use std::{fs, path::PathBuf};

fn main() {
    let file = PathBuf::from(std::env::args_os().nth(1).expect("OTIO path"));
    let folder = file.parent().unwrap();
    let (imported, report) =
        import(&fs::read(&file).unwrap(), Format::Otio, folder.to_str()).unwrap();
    let project = imported.project;
    let sequence = project.sequence(imported.sequences[0]).unwrap();
    let rate = FrameRate::FPS_24;
    assert_eq!(sequence.settings.frame_rate, rate);
    assert_eq!(sequence.duration(), rate.tick_of(108), "{report}");
    let picture = &sequence.video_tracks[0].items;
    assert_eq!(picture.len(), 4);
    assert_eq!(
        (picture[0].start, picture[0].source_in),
        (rate.tick_of(12), rate.tick_of(12))
    );
    assert_eq!(
        (picture[1].start, picture[1].source_in),
        (rate.tick_of(36), rate.tick_of(24))
    );
    assert_eq!(picture[2].start, rate.tick_of(72));
    assert_eq!(picture[3].name, "Black gap");
    assert_eq!(picture[3].start, rate.tick_of(96));
    let track = |name: &str| {
        sequence
            .audio_tracks
            .iter()
            .find(|track| track.name == name)
            .unwrap()
    };
    let muted = track("Shot audio (muted under approved voice)");
    assert!(muted.enabled && muted.muted);
    assert_eq!(
        muted
            .items
            .iter()
            .map(|clip| clip.name.as_str())
            .collect::<Vec<_>>(),
        ["First", "Second"]
    );
    let native = track("Shot audio");
    assert!(native.enabled && !native.muted);
    assert_eq!(native.items[0].start, rate.tick_of(72));
    let voice = &track("Approved voice").items[0];
    assert_eq!(voice.start, rate.tick_of(18));
    assert_eq!(voice.end(), rate.tick_of(54));
    let effect_a = &track("Sound effects 1").items[1];
    let effect_b = &track("Sound effects 2").items[0];
    assert!(effect_a.start < effect_b.start && effect_a.end() > effect_b.start);
    for clip in sequence
        .video_tracks
        .iter()
        .chain(&sequence.audio_tracks)
        .flat_map(|t| &t.items)
    {
        let media = project.item(clip.item).unwrap().as_media().unwrap();
        if let MediaRef::File { path } = &media.media {
            let path = PathBuf::from(path);
            assert!(
                path.is_file() && path.starts_with(folder.join("media")),
                "{path:?}"
            );
        }
    }
    println!("Pinned FilmCraft imported the moved 24 fps edit, trims, gaps, muted source audio, approved voice and overlapping effects.");
}

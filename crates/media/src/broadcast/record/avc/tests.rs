use super::*;

const HEADER: &[u8] = &[0, 0, 0, 1, 0x67, 66, 0xe0, 30, 0x80, 0, 0, 1, 0x68, 0xc0];
const IDR: &[u8] = &[0, 0, 1, 0x65, 0xb8];
fn types(data: &[u8]) -> Vec<u8> {
    nals(data).unwrap().iter().map(|u| u[0] & 31).collect()
}

#[test]
fn every_keyframe_contains_one_parameter_pair_after_aud() -> Result<()> {
    let mut params = Parameters::default();
    assert!(params.frame(IDR).is_err());
    let aud = [0, 0, 0, 1, 9, 0xf0];
    let sei = [0, 0, 1, 6, 0, 0, 3, 1, 0x80];
    let bytes = [&aud[..], HEADER, &sei, IDR].concat();
    let normalized = params.frame(&bytes)?.unwrap();
    assert_eq!(types(&normalized), [9, 7, 8, 6, 5]);
    assert_eq!(nals(&normalized)?[3], &sei[3..]);
    assert_eq!(types(&params.frame(IDR)?.unwrap()), [7, 8, 5]);
    assert_eq!(types(&params.frame(&[0, 0, 1, 0x41, 0xc0])?.unwrap()), [1]);
    assert!(params.frame(HEADER)?.is_none());
    Ok(())
}

#[test]
fn accepts_both_sequence_header_encodings_and_refreshes_sps() -> Result<()> {
    let mut params = Parameters::default();
    let avcc = [
        1, 66, 0xe0, 31, 0xff, 0xe1, 0, 5, 0x67, 66, 0xe0, 31, 0x80, 1, 0, 2, 0x68, 0xc0,
    ];
    for n in 0..avcc.len() {
        assert!(Parameters::default().header(&avcc[..n]).is_err());
    }
    params.header(&avcc)?;
    assert_eq!(nals(&params.frame(IDR)?.unwrap())?[0][3], 31);
    params.header(HEADER)?;
    assert_eq!(nals(&params.frame(IDR)?.unwrap())?[0][3], 30);
    Ok(())
}

#[test]
fn malformed_packets_and_unbounded_video_formats_are_rejected() {
    for bytes in [
        &[][..],
        &[1, 2, 3],
        &[0, 0, 1],
        &[0, 0, 1, 0, 0, 1],
        &[0, 0, 1, 0xff],
        &[0, 0, 1, 5],
        &[0, 0, 1, 7, 100, 1, 2, 3],
        &[3, 0, 0, 1, 8, 1],
    ] {
        assert!(Parameters::default().frame(bytes).is_err(), "{bytes:?}");
    }
    assert!(nals(&[0, 0, 1, 1, 0x80].repeat(4097)).is_err());
    assert_eq!(validate(1920, 1080, 30, 6_000_000).unwrap(), 3_110_400);
    for (w, h, f, b) in [
        (319, 192, 25, 800_000),
        (320, 0, 25, 800_000),
        (u32::MAX, u32::MAX, 30, 1_000_000),
        (1280, 720, 61, 2_000_000),
        (1280, 720, 30, 0),
    ] {
        assert!(validate(w, h, f, b).is_err());
    }
}

// Minimal independent bit reader for inspecting generated Baseline SPS and
// slice headers in the real Windows transform test.
struct Bits {
    data: Vec<u8>,
    pos: usize,
}
impl Bits {
    fn new(payload: &[u8]) -> Self {
        let mut data = Vec::new();
        let mut zeros = 0;
        for &v in payload.iter().take(256) {
            if zeros == 2 && v == 3 {
                zeros = 0;
                continue;
            }
            data.push(v);
            zeros = if v == 0 { zeros + 1 } else { 0 };
        }
        Self { data, pos: 0 }
    }
    fn read(&mut self, count: usize) -> u32 {
        let mut v = 0u32;
        for _ in 0..count {
            let byte = self.data[self.pos / 8];
            v = (v << 1) | u32::from((byte >> (7 - self.pos % 8)) & 1);
            self.pos += 1;
        }
        v
    }
    fn ue(&mut self) -> u32 {
        let mut n = 0;
        while self.read(1) == 0 {
            n += 1;
            assert!(n < 31)
        }
        (1 << n) - 1 + self.read(n)
    }
}
#[test]
fn slice_inspector_distinguishes_intra_predicted_and_b_slices() {
    for (v, kind) in [(0xb8u8, 2), (0xc0, 0), (0xa0, 1)] {
        let mut bits = Bits::new(&[v]);
        assert_eq!(bits.ue(), 0);
        assert_eq!(bits.ue(), kind);
    }
}
#[cfg(windows)]
fn inspect_sps(unit: &[u8]) {
    assert_eq!(unit[1], 66, "Baseline profile");
    let mut b = Bits::new(&unit[4..]);
    b.ue(); // seq_parameter_set_id
    b.ue(); // log2_max_frame_num_minus4
    match b.ue() {
        0 => {
            b.ue();
        }
        1 => {
            b.read(1);
            b.ue();
            b.ue();
            for _ in 0..b.ue() {
                b.ue();
            }
        }
        2 => {}
        value => panic!("Unexpected picture order count type {value}"),
    }
    b.ue();
    b.read(1);
    assert_eq!((b.ue() + 1) * 16, 320);
    assert_eq!((b.ue() + 1) * 16, 192);
    assert_eq!(b.read(1), 1, "Progressive video");
}

#[cfg(windows)]
pub(super) fn synthetic_frames() -> Result<Vec<Frame>> {
    let mut encoder = Encoder::new(320, 192, 25, 850_000)?;
    let mut pixels = vec![128; 320 * 192 * 3 / 2];
    assert!(encoder.write(&pixels[1..], 0, 400_000).is_err());
    assert!(encoder.write(&pixels, 0, 0).is_err());
    let mut frames = Vec::new();
    let count = 77;
    for tick in 0..count {
        let left = tick * 9 % 276;
        for (y, row) in pixels[..320 * 192].chunks_exact_mut(320).enumerate() {
            row.fill(if y < 96 { 40 } else { 76 });
            if (36..144).contains(&y) {
                row[left..left + 44].fill(216)
            }
        }
        let time = tick as i64 * 400_000;
        frames.extend(encoder.write(&pixels, time, 400_000)?);
        if tick == 0 {
            assert!(encoder.write(&pixels, time, 400_000).is_err())
        }
        assert!(tick + 1 - frames.len() <= 16, "Excessive encoder latency");
    }
    frames.extend(encoder.finish()?);
    assert_eq!(frames.len(), count);
    Ok(frames)
}
#[cfg(windows)]
#[test]
fn synthetic_avc_annex_b() -> Result<()> {
    let _com = crate::broadcast::capture::Apartment::new()?;
    let frames = synthetic_frames()?;
    let count = frames.len();
    let mut keys = Vec::new();
    let mut predicted = 0;
    for (i, frame) in frames.iter().enumerate() {
        assert_eq!(frame.time, i as i64 * 400_000);
        assert!(frame.data.starts_with(START));
        let mut sps = false;
        let mut pps = false;
        let mut first_slice = true;
        for unit in nals(&frame.data)? {
            match unit[0] & 31 {
                7 => {
                    inspect_sps(unit);
                    sps = true;
                }
                8 => {
                    assert!(sps);
                    pps = true;
                }
                kind @ (1 | 5) => {
                    let mut b = Bits::new(&unit[1..]);
                    let mb = b.ue();
                    let slice = b.ue() % 5;
                    assert!(matches!(slice, 0 | 2), "Unexpected B, SP or SI slice");
                    if first_slice {
                        assert_eq!(mb, 0);
                        if kind == 5 {
                            assert!(sps && pps);
                            assert_eq!(slice, 2);
                            keys.push(i);
                        } else if slice == 0 {
                            predicted += 1
                        }
                        first_slice = false;
                    }
                }
                _ => {}
            }
        }
        assert!(!first_slice);
    }
    assert_eq!(keys.first(), Some(&0));
    assert!(keys.len() >= 2, "No repeat IDR in 3 seconds: {keys:?}");
    assert!(predicted > 0);
    println!("FREESHOW_AVC_ANNEX_B=PASS frames={count} IDR={keys:?} predicted={predicted}");
    Ok(())
}

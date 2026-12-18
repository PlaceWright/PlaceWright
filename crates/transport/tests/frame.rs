//! The frame on its own: what it rejects beyond damage, and cutting frames from a
//! stream.

use placewright_transport::{decode, encode, frame_len, Control, FrameError, MAX_PAYLOAD};

/// Rewrites a frame's checksum after a deliberate change, so only the change shows.
fn reseal(mut frame: Vec<u8>) -> Vec<u8> {
    let end = frame.len() - 4;
    let crc = crc32fast::hash(&frame[..end]);
    frame[end..].copy_from_slice(&crc.to_le_bytes());
    frame
}

#[test]
fn every_message_round_trips() {
    for message in [
        Control::Hello {
            build_id: String::new(),
        },
        Control::Hello {
            build_id: "build é 7".into(),
        },
        Control::Ping { sequence: u32::MAX },
        Control::Pong { sequence: 0 },
    ] {
        let frame = encode(&message).unwrap();
        assert_eq!(decode::<Control>(&frame), Ok(message));
    }
}

#[test]
fn another_version_is_rejected() {
    let mut frame = encode(&Control::Ping { sequence: 1 }).unwrap();
    frame[0] = 2;
    assert_eq!(
        decode::<Control>(&reseal(frame)),
        Err(FrameError::Version(2))
    );
}

#[test]
fn an_unknown_kind_is_rejected() {
    let mut frame = encode(&Control::Ping { sequence: 1 }).unwrap();
    frame[1] = 200;
    assert_eq!(
        decode::<Control>(&reseal(frame)),
        Err(FrameError::UnknownKind(200))
    );
}

#[test]
fn a_payload_that_does_not_fit_its_kind_is_rejected() {
    // A Hello whose string claims more bytes than the payload holds.
    let mut frame = encode(&Control::Hello {
        build_id: "ab".into(),
    })
    .unwrap();
    frame[6] = 3;
    assert!(matches!(
        decode::<Control>(&reseal(frame)),
        Err(FrameError::Payload(_))
    ));

    // A Ping with a byte left over.
    let mut frame = encode(&Control::Ping { sequence: 1 }).unwrap();
    frame.insert(10, 0);
    frame[2] = 5;
    assert!(matches!(
        decode::<Control>(&reseal(frame)),
        Err(FrameError::Payload(_))
    ));

    // A Hello that is not UTF-8.
    let mut frame = encode(&Control::Hello {
        build_id: "ab".into(),
    })
    .unwrap();
    frame[10] = 0xff;
    assert!(matches!(
        decode::<Control>(&reseal(frame)),
        Err(FrameError::Payload(_))
    ));
}

#[test]
fn a_length_over_the_limit_is_rejected_before_reading_on() {
    let mut header = vec![1, 2];
    header.extend_from_slice(&(MAX_PAYLOAD as u32 + 1).to_le_bytes());
    assert_eq!(
        frame_len(&header),
        Err(FrameError::TooLarge {
            size: MAX_PAYLOAD + 1,
            max: MAX_PAYLOAD,
        })
    );
    assert!(matches!(
        decode::<Control>(&header),
        Err(FrameError::TooLarge { .. })
    ));
}

#[test]
fn frames_can_be_cut_from_a_stream() {
    let messages = [
        Control::Hello {
            build_id: "x".into(),
        },
        Control::Ping { sequence: 5 },
        Control::Pong { sequence: 5 },
    ];
    let stream: Vec<u8> = messages.iter().flat_map(|m| encode(m).unwrap()).collect();

    assert_eq!(frame_len(&stream[..5]), Ok(None));
    let mut rest = &stream[..];
    let mut out = Vec::new();
    while let Some(len) = frame_len(rest).unwrap() {
        out.push(decode::<Control>(&rest[..len]).unwrap());
        rest = &rest[len..];
    }
    assert!(rest.is_empty());
    assert_eq!(out, messages);
}

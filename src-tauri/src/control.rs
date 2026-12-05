use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    Touch {
        operation: String,
        x: f64,
        y: f64,
        width: u16,
        height: u16,
    },
    Key {
        down: bool,
        code: u32,
        #[serde(default)]
        modifiers: u32,
    },
    Text {
        text: String,
    },
    Paste {
        text: String,
    },
}

pub fn encode(event: Input) -> Result<Vec<u8>, String> {
    match event {
        Input::Touch {
            operation,
            x,
            y,
            width,
            height,
        } => {
            let action = match operation.as_str() {
                "d" => 0,
                "u" => 1,
                "m" => 2,
                _ => return Err("Unknown touch".into()),
            };
            if width == 0 || height == 0 || !x.is_finite() || !y.is_finite() {
                return Err("Inadmissible touch coordinates".into());
            }
            let pixel = |v: f64, size: u16| (v as f32 * f32::from(size)) as i32;
            let mut out = vec![2, action];
            // A virtual finger, including when the Mac pointer is a mouse.
            out.extend_from_slice(&(-42i64).to_be_bytes());
            out.extend_from_slice(&pixel(x, width).to_be_bytes());
            out.extend_from_slice(&pixel(y, height).to_be_bytes());
            out.extend_from_slice(&width.to_be_bytes());
            out.extend_from_slice(&height.to_be_bytes());
            out.extend_from_slice(&(if action == 1 { 0u16 } else { u16::MAX }).to_be_bytes());
            out.extend_from_slice(&1u32.to_be_bytes());
            out.extend_from_slice(&1u32.to_be_bytes());
            Ok(out)
        }
        Input::Key {
            down,
            code,
            modifiers,
        } => {
            let mut out = vec![0, u8::from(!down)];
            out.extend_from_slice(&code.to_be_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&modifiers.to_be_bytes());
            Ok(out)
        }
        Input::Text { text } => {
            if text.len() > 300 {
                return Err("Too long a keyboard event".into());
            }
            let mut out = vec![1];
            out.extend_from_slice(&(text.len() as u32).to_be_bytes());
            out.extend_from_slice(text.as_bytes());
            Ok(out)
        }
        Input::Paste { text } => {
            if text.len() > 256 * 1024 - 14 {
                return Err("Text exceeds the size of a single scrcpy message".into());
            }
            // scrcpy SDK keyboard: Ctrl+A, synchronize clipboard, Ctrl+V.
            // Holding the physical modifier matters for browser text fields.
            let key = |down, code, modifiers| {
                encode(Input::Key {
                    down,
                    code,
                    modifiers,
                })
            };
            let ctrl_left = 0x3000;
            let mut out = key(true, 113, ctrl_left)?;
            out.extend(key(true, 29, ctrl_left)?);
            out.extend(key(false, 29, ctrl_left)?);
            out.push(9);
            out.extend_from_slice(&[0; 9]); // sequence=0, paste=false
            out.extend_from_slice(&(text.len() as u32).to_be_bytes());
            out.extend_from_slice(text.as_bytes());
            out.extend(key(true, 50, ctrl_left)?);
            out.extend(key(false, 50, ctrl_left)?);
            out.extend(key(false, 113, 0)?);
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_uses_encoded_frame_dimensions_in_network_order() {
        let bytes = encode(Input::Touch {
            operation: "d".into(),
            x: 0.25,
            y: 0.75,
            width: 200,
            height: 400,
        })
        .unwrap();
        assert_eq!(bytes.len(), 32);
        assert_eq!(&bytes[2..10], &(-42i64).to_be_bytes());
        assert_eq!(&bytes[24..], &[0, 0, 0, 1, 0, 0, 0, 1]);
        assert_eq!(&bytes[..2], &[2, 0]);
        assert_eq!(&bytes[10..22], &[0, 0, 0, 50, 0, 0, 1, 44, 0, 200, 1, 144]);
        assert_eq!(&bytes[22..24], &[255, 255]);
    }

    #[test]
    fn release_uses_actual_exit_coordinates() {
        let bytes = encode(Input::Touch {
            operation: "u".into(),
            x: -0.01,
            y: 1.,
            width: 200,
            height: 400,
        })
        .unwrap();
        assert_eq!(&bytes[10..18], &[255, 255, 255, 254, 0, 0, 1, 144]);
        assert_eq!(&bytes[22..24], &[0, 0]);
    }

    #[test]
    fn fractional_coordinate_uses_android_bridge_precision() {
        let bytes = encode(Input::Touch {
            operation: "m".into(),
            x: 0.575,
            y: 0.0,
            width: 200,
            height: 400,
        })
        .unwrap();
        assert_eq!(i32::from_be_bytes(bytes[10..14].try_into().unwrap()), 115);
    }

    #[test]
    fn standalone_paste_holds_ctrl_across_selection_and_clipboard_sync() {
        let bytes = encode(Input::Paste { text: "я".into() }).unwrap();
        let key = |down, code, modifiers| {
            encode(Input::Key {
                down,
                code,
                modifiers,
            })
            .unwrap()
        };
        assert_eq!(&bytes[0..14], key(true, 113, 0x3000));
        assert_eq!(&bytes[14..28], key(true, 29, 0x3000));
        assert_eq!(&bytes[28..42], key(false, 29, 0x3000));
        assert_eq!(
            &bytes[42..58],
            &[9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0xd1, 0x8f]
        );
        assert_eq!(&bytes[58..72], key(true, 50, 0x3000));
        assert_eq!(&bytes[72..86], key(false, 50, 0x3000));
        assert_eq!(&bytes[86..], key(false, 113, 0));
    }

    #[test]
    fn text_length_is_utf8_bytes() {
        assert_eq!(
            encode(Input::Text { text: "я".into() }).unwrap(),
            vec![1, 0, 0, 0, 2, 0xd1, 0x8f]
        );
    }
}

/// Read the PNG header for a station artwork asset. This does not register it in a game.
pub fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32), &'static str> {
    if bytes.len() < 33 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return Err("invalid PNG header");
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    if width == 0 || height == 0 {
        return Err("empty image");
    }
    Ok((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_station_assets() {
        assert_eq!(
            png_dimensions(include_bytes!("../assets/icon.png")),
            Ok((256, 256))
        );
        assert_eq!(
            png_dimensions(include_bytes!("../assets/icon-round.png")),
            Ok((256, 256))
        );
        assert!(png_dimensions(b"invalid").is_err());
    }
}

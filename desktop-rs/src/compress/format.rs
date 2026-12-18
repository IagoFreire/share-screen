//! What the copy comes out as: the kinds of file Windows' own encoders write.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    /// Plays everywhere, and Discord shows it in the chat.
    #[default]
    H264,
    /// More picture for the same size, but not every device plays it.
    Hevc,
    /// For old Windows players; Discord only offers it as a download.
    Wmv,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::H264, Self::Hevc, Self::Wmv];

    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "MP4 (H.264)",
            Self::Hevc => "MP4 (H.265)",
            Self::Wmv => "WMV",
        }
    }

    /// The line under the picker.
    pub fn note(self) -> &'static str {
        match self {
            Self::H264 => "Toca em qualquer lugar e aparece direto no chat do Discord.",
            Self::Hevc => {
                "Mais qualidade no mesmo tamanho, mas nem todo celular ou navegador \
                 consegue tocar no Discord."
            }
            Self::Wmv => {
                "Para players antigos do Windows. O Discord não mostra no chat, só como \
                 arquivo para baixar."
            }
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::H264 | Self::Hevc => "mp4",
            Self::Wmv => "wmv",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mp4_is_the_default_and_wmv_keeps_its_extension() {
        assert_eq!(Format::default(), Format::H264);
        assert_eq!(Format::Hevc.extension(), "mp4");
        assert_eq!(Format::Wmv.extension(), "wmv");
    }
}

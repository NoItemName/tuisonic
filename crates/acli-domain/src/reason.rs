//! Why something failed, when the text is filled into a larger message.

use std::fmt;

use crate::Lang;

/// The detail of a [`SourceError`](crate::SourceError) or of a playback failure.
/// Like them, it must not contain URLs or credentials. `Display` is English.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// Text from elsewhere (a library, the system, the server), shown as it is.
    Other(String),
    /// The server address cannot be used.
    InvalidAddress,
    /// The server took too long.
    TimedOut,
    /// No connection could be made.
    CouldNotConnect,
    /// An HTTP error status without a Subsonic error.
    HttpError,
    /// A server message that echoed a secret.
    MessageWithheld,
    /// Token login is refused and the password must not travel in clear.
    PasswordLoginNeedsHttps,
    /// The body starts as JSON but is not.
    InvalidJson,
    /// The body starts as neither format.
    NeitherJsonNorXml,
    /// The body has no Subsonic envelope.
    MissingResponse,
    /// The envelope has a status other than success or failure.
    UnknownStatus,
    /// A broken XML attribute.
    InvalidXmlAttribute,
    /// Broken XML.
    InvalidXml,
    /// XML that ends too early.
    TruncatedXml,
    /// An image where data was expected.
    UnexpectedImage,
    /// Data where an image was expected.
    ExpectedImage,
    /// There is no audio output device.
    NoOutputDevice,
    /// The device wants samples in a format that cannot be produced.
    UnsupportedSampleFormat(String),
    /// The output device was lost twice in a row.
    DeviceKeepsFailing,
    /// The output device was lost and could not be reopened.
    OutputLost(Box<Reason>),
    /// The decoding thread ended without saying why.
    PlaybackStopped,
    /// The stream could not be decoded.
    CannotDecode(Box<Reason>),
    /// The file holds no audio track.
    NoAudioTrack,
    /// The audio track does not describe itself.
    NoAudioParameters,
    /// The position could not be reached.
    CannotSeek,
    /// The sample rate could not be converted.
    CannotResample(String),
    /// The server answered the stream request with an error.
    StreamRefused,
    /// The same, with an HTTP error status.
    StreamRefusedStatus(u16),
    /// The same, with the server's own message.
    StreamRefusedMessage(String),
    /// A partial response that does not start where asked.
    WrongByteRange,
    /// The file has another length than before.
    StreamChanged,
    /// A transport error while downloading, as the HTTP library tells it.
    Network(String),
    /// The connection broke while downloading.
    DownloadInterrupted,
    /// The body ended before its announced length.
    DownloadCutShort,
    /// The download could not be stored.
    CannotWriteTemp(String),
}

impl Reason {
    /// The text for the user in `lang`.
    pub fn message(&self, lang: Lang) -> String {
        let pick = |es: &str, en: &str| match lang {
            Lang::Es => es.to_owned(),
            Lang::En => en.to_owned(),
        };
        match self {
            Self::Other(text) => text.clone(),
            Self::InvalidAddress => pick(
                "la dirección del servidor no es válida",
                "invalid server address",
            ),
            Self::TimedOut => pick("se agotó el tiempo de espera", "timed out"),
            Self::CouldNotConnect => pick("no se pudo conectar", "could not connect"),
            Self::HttpError => pick("error HTTP", "HTTP error"),
            Self::MessageWithheld => pick(
                "(mensaje del servidor omitido)",
                "(server message withheld)",
            ),
            Self::PasswordLoginNeedsHttps => pick(
                "este servidor necesita entrar con contraseña, lo que requiere https",
                "this server needs a password login, which requires https",
            ),
            Self::InvalidJson => pick("JSON inválido", "invalid JSON"),
            Self::NeitherJsonNorXml => pick("no es JSON ni XML", "neither JSON nor XML"),
            Self::MissingResponse => pick("falta subsonic-response", "missing subsonic-response"),
            Self::UnknownStatus => {
                pick("estado de respuesta desconocido", "unknown response status")
            }
            Self::InvalidXmlAttribute => pick("atributo XML inválido", "invalid XML attribute"),
            Self::InvalidXml => pick("XML inválido", "invalid XML"),
            Self::TruncatedXml => pick("XML incompleto", "truncated XML"),
            Self::UnexpectedImage => pick("llegó una imagen inesperada", "unexpected image"),
            Self::ExpectedImage => pick("se esperaba una imagen", "expected an image"),
            Self::NoOutputDevice => pick("no hay ningún dispositivo de salida", "no output device"),
            Self::UnsupportedSampleFormat(format) => format!(
                "{} {format}",
                pick(
                    "formato de muestra no admitido",
                    "unsupported sample format"
                )
            ),
            Self::DeviceKeepsFailing => {
                pick("el dispositivo sigue fallando", "the device keeps failing")
            }
            Self::OutputLost(why) => format!(
                "{}: {}",
                pick("se perdió la salida de audio", "audio output lost"),
                why.message(lang)
            ),
            Self::PlaybackStopped => pick(
                "la reproducción se detuvo inesperadamente",
                "playback stopped unexpectedly",
            ),
            Self::CannotDecode(why) => format!(
                "{}: {}",
                pick("no se puede decodificar", "cannot decode"),
                why.message(lang)
            ),
            Self::NoAudioTrack => pick("no hay ninguna pista de audio", "no audio track"),
            Self::NoAudioParameters => {
                pick("faltan los parámetros del audio", "no audio parameters")
            }
            Self::CannotSeek => pick(
                "no se puede saltar dentro de esta transmisión",
                "cannot seek in this stream",
            ),
            Self::CannotResample(why) => format!(
                "{}: {why}",
                pick("no se puede remuestrear", "cannot resample")
            ),
            Self::StreamRefused => refused(lang),
            Self::StreamRefusedStatus(status) => format!("{} (HTTP {status})", refused(lang)),
            Self::StreamRefusedMessage(text) => format!("{}: {text}", refused(lang)),
            Self::WrongByteRange => pick(
                "el servidor devolvió otro rango de bytes",
                "the server returned the wrong byte range",
            ),
            Self::StreamChanged => pick(
                "la transmisión cambió en el servidor",
                "the stream changed on the server",
            ),
            Self::Network(why) => {
                format!("{}: {why}", pick("error de red", "network error"))
            }
            Self::DownloadInterrupted => pick(
                "error de red: se interrumpió la descarga",
                "network error: the download was interrupted",
            ),
            Self::DownloadCutShort => pick(
                "error de red: la descarga quedó incompleta",
                "network error: the download was cut short",
            ),
            Self::CannotWriteTemp(why) => format!(
                "{}: {why}",
                pick(
                    "no se puede escribir el archivo temporal",
                    "cannot write the temporary file"
                )
            ),
        }
    }
}

fn refused(lang: Lang) -> String {
    match lang {
        Lang::Es => "el servidor rechazó la transmisión",
        Lang::En => "the server refused the stream",
    }
    .to_owned()
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message(Lang::En))
    }
}

impl std::error::Error for Reason {}

impl From<String> for Reason {
    fn from(text: String) -> Self {
        Self::Other(text)
    }
}

impl From<&str> for Reason {
    fn from(text: &str) -> Self {
        Self::Other(text.to_owned())
    }
}

//! Which of the two `.avroskin` formats a file is (`docs/SKIN_FORMAT.md` §2).
//!
//! The formats are told apart by *content*, never by name or extension, but the
//! two questions are answered differently because the original application
//! answers them differently:
//!
//! * a file whose root is `<svg>` is a **vector** skin only when it carries the
//!   `urn:avro:skin` manifest; a plain SVG is not a skin at all;
//! * every other document is the **legacy** format, and its version comes from
//!   `<AvroKeyboardVersion>` — **not** from the root element's name. `5` is the
//!   format this build reads; `4` is the format the original converts and this
//!   build refuses, by name.
//!
//! The version node is the authority because that is what the original reads:
//! `clsSkinLayoutConverter.NeedConversion` converts on `'4'` and keeps `'5'`,
//! and `SkinLoader.LoadSkin` refuses anything that is not `'5'`. It never looks
//! at the root element name, and the shipped skins prove why that matters:
//! measured, four of the twelve (`Avro Flat`, all four variants) have a `<Skin>`
//! root **and** `AvroKeyboardVersion` `5` with the full v5 node set. Keying on
//! the root would reject four skins the original loads today.
//!
//! Nothing is decoded as text for the format decision itself: the root element's
//! name is read from raw bytes, so a file that is not UTF-8 still classifies as
//! "not a skin" instead of failing with an encoding error first. Both branches
//! then parse the document to answer their question, which is why the parse
//! errors below are [`SkinError::Malformed`] rather than "not a skin".

use crate::skin::{AVRO_NAMESPACE, MAX_SKIN_BYTES, SkinError, SkinFormat};

/// The UTF-8 byte-order mark, which a text editor may have put in front of the
/// XML declaration.
const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// The node that decides a legacy document's version.
const VERSION_NODE: &str = "AvroKeyboardVersion";

/// Which format `bytes` is, or why they are not a skin.
///
/// # Errors
///
/// [`SkinError::TooLarge`] before anything else (the length is checked, not the
/// content); [`SkinError::DtdNotAllowed`] for a document that declares a DTD;
/// [`SkinError::NotASkin`] when there is no root element at all;
/// [`SkinError::MissingManifest`] for an SVG without the skin manifest;
/// [`SkinError::UnsupportedVersion`] For a legacy document that is not version 5
/// (`4` for the version the original converts, and the version the file names
/// otherwise); [`SkinError::Malformed`] when the document cannot be parsed.
pub fn sniff(bytes: &[u8]) -> Result<SkinFormat, SkinError> {
    if bytes.len() > MAX_SKIN_BYTES {
        return Err(SkinError::TooLarge {
            bytes: bytes.len(),
            limit: MAX_SKIN_BYTES,
        });
    }
    let start = if bytes.starts_with(&BOM) {
        BOM.len()
    } else {
        0
    };
    let at = skip_preamble(bytes, start)?;
    let root = root_name(bytes, at).ok_or(SkinError::NotASkin)?;
    if root == b"svg" {
        if has_manifest(bytes, at)? {
            Ok(SkinFormat::Vector)
        } else {
            Err(SkinError::MissingManifest)
        }
    } else {
        legacy_version(bytes, at)
    }
}

/// The legacy version a non-SVG document declares.
///
/// The root element's name is deliberately not consulted: the original reads the
/// version node, and four shipped files are `<Skin>`-rooted v5 documents. The
/// search covers the whole document because the node is a child of whichever
/// root the author wrote, and the format does not constrain that.
pub(crate) fn legacy_version(bytes: &[u8], at: usize) -> Result<SkinFormat, SkinError> {
    let document = document(bytes, at)?;
    let declared = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == VERSION_NODE);
    let Some(declared) = declared else {
        // `SkinLoader.LoadSkin` refuses a document that is not exactly "5", and
        // "no version" is not exactly "5".
        return Err(SkinError::UnsupportedVersion(String::from("none")));
    };
    let version = declared.text().unwrap_or_default().trim();
    if version == "5" {
        Ok(SkinFormat::LegacyV5)
    } else if version.is_empty() {
        Err(SkinError::UnsupportedVersion(String::from("none")))
    } else {
        Err(SkinError::UnsupportedVersion(version.to_owned()))
    }
}

/// Whether an SVG document holds the `urn:avro:skin` manifest of §3.1.
///
/// The manifest has one legal place — `<metadata>` under the root — so this is
/// the same walk the readers do, and a manifest dumped anywhere else is "no
/// manifest" rather than a second way to be a skin.
fn has_manifest(bytes: &[u8], at: usize) -> Result<bool, SkinError> {
    let document = document(bytes, at)?;
    let root = document.root_element();
    let manifest = root
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "metadata")
        .and_then(|metadata| {
            metadata.children().find(|child| {
                child.is_element()
                    && child.tag_name().name() == "skin"
                    && child.tag_name().namespace() == Some(AVRO_NAMESPACE)
            })
        });
    Ok(manifest.is_some())
}

/// The document as XML, or why it is not.
///
/// Parsing starts at the root element, not at the first byte: BOM, whitespace,
/// comments and processing instructions have already been skipped, and a
/// document that puts whitespace before its XML declaration is invalid XML that
/// this reader is willing to read anyway — the declaration carries the encoding,
/// and the bytes are already decoded as UTF-8 by the time this runs.
///
/// A DTD is refused by the parser's defaults as well as by [`skip_preamble`],
/// which is belt and braces on purpose: entity expansion is exactly the kind of
/// thing a file dropped into a skins folder must not be able to ask for.
fn document(bytes: &[u8], at: usize) -> Result<roxmltree::Document<'_>, SkinError> {
    let text = std::str::from_utf8(&bytes[at..])
        .map_err(|_| SkinError::Malformed(String::from("the file is not UTF-8")))?;
    roxmltree::Document::parse_with_options(text, Default::default())
        .map_err(|error| SkinError::Malformed(error.to_string()))
}

/// The index of the root element's `<`, after the parts of a document that may
/// precede it.
///
/// Public within the crate so the legacy reader starts where the sniffer stopped:
/// a document with a UTF-8 BOM, comments and an XML declaration must parse the
/// same way in both, and one implementation of the skip is one place to be right.
pub(crate) fn preamble(bytes: &[u8]) -> Result<usize, SkinError> {
    let start = if bytes.starts_with(&BOM) {
        BOM.len()
    } else {
        0
    };
    skip_preamble(bytes, start)
}

/// The index of the first `<` of the root element, after the parts of a
/// document that may precede it.
///
/// BOM, whitespace, the XML declaration, processing instructions and comments
/// are all legal and all skipped, in any order and any number: an editor that
/// writes three comments before `<svg>` must not change the answer. A DTD is the
/// one preamble a skin may not have.
fn skip_preamble(bytes: &[u8], mut at: usize) -> Result<usize, SkinError> {
    loop {
        at = skip_whitespace(bytes, at);
        let rest = bytes.get(at..).ok_or(SkinError::NotASkin)?;
        if rest.starts_with(b"<?") {
            at = past(bytes, at + 2, b"?>")?;
        } else if rest.starts_with(b"<!--") {
            at = past(bytes, at + 4, b"-->")?;
        } else if rest.starts_with(b"<!DOCTYPE") {
            return Err(SkinError::DtdNotAllowed);
        } else if rest.starts_with(b"<") {
            return Ok(at);
        } else {
            // Text before the root, or an empty file: not a skin.
            return Err(SkinError::NotASkin);
        }
    }
}

/// The name of the element whose `<` is at `at`.
///
/// `None` for anything that is not a start tag: an end tag, a comment that got
/// this far, a `<` with nothing name-like behind it.
fn root_name(bytes: &[u8], at: usize) -> Option<&[u8]> {
    let mut i = at.checked_add(1)?;
    let first = *bytes.get(i)?;
    if !(first.is_ascii_alphabetic() || first == b'_' || first == b':') {
        return None;
    }
    let start = i;
    while let Some(&byte) = bytes.get(i) {
        if byte.is_ascii_whitespace() || byte == b'>' || byte == b'/' {
            break;
        }
        i += 1;
    }
    (i > start).then(|| &bytes[start..i])
}

/// The first index at or after `at` that is not ASCII whitespace.
fn skip_whitespace(bytes: &[u8], mut at: usize) -> usize {
    while let Some(byte) = bytes.get(at) {
        if !byte.is_ascii_whitespace() {
            break;
        }
        at += 1;
    }
    at
}

/// The index just past the first `terminator` at or after `from`.
///
/// An unterminated comment or processing instruction means the file is not a
/// document at all, so it reports as "not a skin" rather than as malformed XML:
/// nothing has been parsed yet, and the message a user needs is about the file,
/// not about a parser.
fn past(bytes: &[u8], from: usize, terminator: &[u8]) -> Result<usize, SkinError> {
    let rest = bytes.get(from..).ok_or(SkinError::NotASkin)?;
    match find(rest, terminator) {
        Some(offset) => Ok(from + offset + terminator.len()),
        None => Err(SkinError::NotASkin),
    }
}

/// The first index of `needle` in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTOR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
  <metadata>
    <avro:skin xmlns:avro="urn:avro:skin" format="svg" version="1"/>
  </metadata>
</svg>"#;

    /// The shape of a real shipped skin, trimmed to the nodes `sniff` cares
    /// about: the version node and the root are independent.
    const LEGACY_BODY: &str = r#"
  <AvroKeyboardVersion>5</AvroKeyboardVersion>
  <SkinName><![CDATA[Avro Flat (Red)]]></SkinName>
  <TopBarWidth>288</TopBarWidth>
  <TopBarHeight>32</TopBarHeight>"#;

    fn legacy(root: &str) -> Vec<u8> {
        format!("<{root}>{LEGACY_BODY}</{root}>").into_bytes()
    }

    #[test]
    fn an_svg_root_with_a_manifest_is_a_vector_skin() {
        assert_eq!(sniff(VECTOR), Ok(SkinFormat::Vector));
    }

    #[test]
    fn an_svg_root_without_a_manifest_is_not_a_skin() {
        // A plain SVG drawing is not a skin: there is no layout to draw.
        let plain = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#;
        assert_eq!(sniff(plain), Err(SkinError::MissingManifest));
    }

    #[test]
    fn a_layout_root_with_version_five_is_a_legacy_v5_skin() {
        assert_eq!(sniff(&legacy("Layout")), Ok(SkinFormat::LegacyV5));
    }

    #[test]
    fn a_skin_root_with_version_five_is_read_as_v5() {
        // Measured: all four `Avro Flat` files look exactly like this. The
        // original never reads the root name, so neither may this build.
        assert_eq!(sniff(&legacy("Skin")), Ok(SkinFormat::LegacyV5));
    }

    #[test]
    fn the_version_node_decides_even_when_the_root_is_something_else() {
        assert_eq!(
            sniff(&legacy("SomethingElse")),
            Ok(SkinFormat::LegacyV5),
            "the root name is not authoritative",
        );
    }

    #[test]
    fn a_layout_root_with_version_four_is_refused() {
        let bytes = br#"<Layout><AvroKeyboardVersion>4</AvroKeyboardVersion></Layout>"#;
        assert_eq!(
            sniff(bytes),
            Err(SkinError::UnsupportedVersion(String::from("4"))),
        );
    }

    #[test]
    fn a_version_four_document_is_refused_whatever_its_root() {
        let bytes = br#"<Skin><AvroKeyboardVersion>4</AvroKeyboardVersion></Skin>"#;
        assert_eq!(
            sniff(bytes),
            Err(SkinError::UnsupportedVersion(String::from("4"))),
        );
    }

    #[test]
    fn a_document_without_a_version_is_unsupported() {
        for bytes in [
            &br#"<Layout><SkinName><![CDATA[x]]></SkinName></Layout>"#[..],
            &br#"<Skin></Skin>"#[..],
            &br#"<Recipes><Recipe/></Recipes>"#[..],
        ] {
            assert_eq!(
                sniff(bytes),
                Err(SkinError::UnsupportedVersion(String::from("none"))),
                "{:?}",
                std::str::from_utf8(bytes),
            );
        }
    }

    #[test]
    fn a_preamble_of_any_shape_is_skipped() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&BOM);
        bytes.extend_from_slice(
            b"\r\n  <?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- first -->\n<!-- second -->\n<?editing-tool keep?>\n\t",
        );
        bytes.extend_from_slice(VECTOR);
        assert_eq!(sniff(&bytes), Ok(SkinFormat::Vector));
    }

    #[test]
    fn a_doctype_is_refused() {
        let bytes = br#"<?xml version="1.0"?><!DOCTYPE svg SYSTEM "svg10.dtd"><svg/>"#;
        assert_eq!(sniff(bytes), Err(SkinError::DtdNotAllowed));
    }

    #[test]
    fn a_file_that_is_not_xml_at_all_is_not_a_skin() {
        for bytes in [
            &b""[..],
            &b"   \r\n\t "[..],
            &b"PK\x03\x04 a zip"[..],
            &b"\x89PNG\r\n\x1a\n"[..],
            &b"<!ELEMENT nope>"[..],
            &b"<!-- unterminated"[..],
            &b"<?xml version=\"1.0\"?>"[..],
            &b"</Layout>"[..],
        ] {
            assert_eq!(sniff(bytes), Err(SkinError::NotASkin), "{bytes:?}");
        }
    }

    #[test]
    fn a_file_over_the_limit_is_refused_before_it_is_looked_at() {
        let bytes = vec![b' '; MAX_SKIN_BYTES + 1];
        assert_eq!(
            sniff(&bytes),
            Err(SkinError::TooLarge {
                bytes: MAX_SKIN_BYTES + 1,
                limit: MAX_SKIN_BYTES,
            }),
        );
    }

    #[test]
    fn a_file_exactly_at_the_limit_is_still_read() {
        let bytes = vec![b' '; MAX_SKIN_BYTES];
        assert_eq!(sniff(&bytes), Err(SkinError::NotASkin));
    }
}

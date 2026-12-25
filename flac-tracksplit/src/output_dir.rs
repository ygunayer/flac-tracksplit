//! The directory that tracks get written to, optionally depending on the album's tags.

use anyhow::{Context, bail};
use std::{ffi::OsString, path::PathBuf};

/// Where to write the tracks of a disc.
#[derive(Debug, Clone, PartialEq)]
pub enum OutputDir {
    /// A base directory, in which tracks are sorted into directories by artist and album.
    Base(PathBuf),
    /// A pattern for the directory that directly contains an album's tracks.
    Pattern(DirPattern),
}

/// A directory name containing placeholders like `{album_name}`.
#[derive(Debug, Clone, PartialEq)]
pub struct DirPattern(Vec<Segment>);

#[derive(Debug, Clone, PartialEq)]
enum Segment {
    Literal(String),
    Placeholder(Placeholder),
}

/// A detail about an album, which a [DirPattern] can refer to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placeholder {
    /// `{album_artist}`
    Artist,
    /// `{album_name}`
    Name,
    /// `{album_year}`
    Year,
}

impl Placeholder {
    pub const ALL: [Self; 3] = [Self::Artist, Self::Name, Self::Year];

    /// The name to write between braces.
    pub fn name(self) -> &'static str {
        match self {
            Self::Artist => "album_artist",
            Self::Name => "album_name",
            Self::Year => "album_year",
        }
    }

    /// The tags that can provide a value, in order of preference.
    fn tags(self) -> &'static [&'static str] {
        match self {
            Self::Artist => &["ALBUMARTIST", "ARTIST"],
            Self::Name => &["ALBUM"],
            Self::Year => &["DATE", "YEAR"],
        }
    }

    pub(crate) fn value(self, album_tag: impl Fn(&str) -> Option<String>) -> Option<String> {
        self.tags().iter().find_map(|name| {
            let value = album_tag(name)?;
            let value = match self {
                // Dates can be more specific than a year, e.g. 1999-12-31.
                Self::Year => value
                    .split(|c: char| !c.is_ascii_digit())
                    .find(|digits| digits.len() == 4)?,
                _ => value.trim(),
            };
            (!value.is_empty()).then(|| value.to_string())
        })
    }
}

impl OutputDir {
    /// Parse a directory name that may contain placeholders.
    ///
    /// Literal braces are written as `{{` and `}}`.
    pub fn parse(dir: OsString) -> anyhow::Result<Self> {
        let Some(text) = dir.to_str() else {
            // Not unicode, but still a perfectly good directory name.
            return Ok(Self::Base(dir.into()));
        };
        let DirPattern(mut segments) = DirPattern::parse(text)?;
        Ok(match segments.as_mut_slice() {
            [] => Self::Base(PathBuf::new()),
            [Segment::Literal(dir)] => Self::Base(std::mem::take(dir).into()),
            _ => Self::Pattern(DirPattern(segments)),
        })
    }
}

impl DirPattern {
    /// Parse a directory name that may contain placeholders.
    ///
    /// Unlike with [OutputDir::parse], the result is a pattern even if there
    /// are no placeholders, so tracks are put directly into the directory.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let mut segments = vec![];
        let mut literal = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' | '}' if chars.peek() == Some(&c) => {
                    chars.next();
                    literal.push(c);
                }
                '{' => {
                    let mut name = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some(c) => name.push(c),
                            None => bail!(
                                "'{{' without a matching '}}' (write '{{{{' for a literal brace)"
                            ),
                        }
                    }
                    let placeholder = Placeholder::ALL
                        .into_iter()
                        .find(|placeholder| placeholder.name() == name)
                        .with_context(|| {
                            format!(
                                "unknown placeholder {{{name}}}, expected one of {}",
                                Placeholder::ALL
                                    .map(|p| format!("{{{}}}", p.name()))
                                    .join(", ")
                            )
                        })?;
                    if !literal.is_empty() {
                        segments.push(Segment::Literal(std::mem::take(&mut literal)));
                    }
                    segments.push(Segment::Placeholder(placeholder));
                }
                '}' => bail!("'}}' without a matching '{{' (write '}}}}' for a literal brace)"),
                c => literal.push(c),
            }
        }
        if !literal.is_empty() {
            segments.push(Segment::Literal(literal));
        }
        Ok(Self(segments))
    }

    /// Fill in the placeholders, given a function to look up the value of an album's tag.
    pub(crate) fn resolve(
        &self,
        album_tag: impl Fn(&str) -> Option<String>,
    ) -> anyhow::Result<PathBuf> {
        let mut dir = String::new();
        for segment in &self.0 {
            match segment {
                Segment::Literal(text) => dir.push_str(text),
                Segment::Placeholder(placeholder) => {
                    let value = placeholder.value(&album_tag).with_context(|| {
                        format!(
                            "can't fill in {{{}}} in the output directory: the album has no usable {} tag",
                            placeholder.name(),
                            placeholder.tags().join(" or ")
                        )
                    })?;
                    match value.as_str() {
                        // Tags must not be able to refer to other directories.
                        "." | ".." => dir.push_str(&value.replace('.', "_")),
                        _ => dir.push_str(&crate::Track::sanitize_pathname(&value)),
                    }
                }
            }
        }
        Ok(dir.into())
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn resolve(pattern: &str, tags: &[(&str, &str)]) -> anyhow::Result<PathBuf> {
        match OutputDir::parse(pattern.into())? {
            OutputDir::Base(dir) => Ok(dir),
            OutputDir::Pattern(pattern) => pattern.resolve(|name| {
                tags.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.to_string())
            }),
        }
    }

    #[test]
    fn plain_directories() {
        for (dir, expected) in [
            ("./", "./"),
            ("../a (b) %c", "../a (b) %c"),
            ("{{a}}", "{a}"),
        ] {
            assert_eq!(
                OutputDir::parse(dir.into()).unwrap(),
                OutputDir::Base(expected.into())
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_directories() {
        use std::os::unix::ffi::OsStringExt;
        let dir = OsString::from_vec(b"K\xe4se{x".to_vec());
        assert_eq!(
            OutputDir::parse(dir.clone()).unwrap(),
            OutputDir::Base(dir.into())
        );
    }

    #[test]
    fn fills_in_placeholders() {
        let tags = [
            ("ARTIST", "AC/DC"),
            ("ALBUM", " Live: One "),
            ("DATE", "1999-12-31"),
        ];
        for (pattern, expected) in [
            ("../{album_name} ({album_year})", "../Live_ One (1999)"),
            ("{album_artist}/{{x}}{album_year}", "AC_DC/{x}1999"),
        ] {
            assert_eq!(resolve(pattern, &tags).unwrap(), PathBuf::from(expected));
        }
    }

    #[test]
    fn tags_cannot_escape() {
        let dir = resolve("a/{album_name}/b", &[("ALBUM", "..")]).unwrap();
        assert_eq!(dir, PathBuf::from("a/__/b"));
    }

    #[test]
    fn rejects_unsatisfiable_patterns() {
        for tags in [&[][..], &[("DATE", "")], &[("DATE", "unknown")]] {
            let error = resolve("{album_year}", tags).unwrap_err().to_string();
            assert!(error.contains("{album_year}"), "{error}");
            assert!(error.contains("DATE or YEAR"), "{error}");
        }
    }

    #[test]
    fn rejects_malformed_patterns() {
        for (pattern, message) in [
            ("{album}", "unknown placeholder {album}"),
            ("a{album_name", "'{' without"),
            ("a}b", "'}' without"),
        ] {
            let error = OutputDir::parse(pattern.into()).unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
        }
    }
}

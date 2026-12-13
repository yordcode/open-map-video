//! Shared COLLADA controller inputs and bounded data accessors.
use super::{Ids, Xml, child, children, number, reference, required, text};
use anyhow::{Context, Result, ensure};

const PACKED_LIMIT: usize = 8_000_000;

pub(super) fn input<'a, 'input>(
    node: Xml<'a, 'input>,
    semantic: &str,
    ids: &Ids<'a, 'input>,
) -> Result<(usize, Xml<'a, 'input>)> {
    let mut inputs =
        children(node, "input").filter(|input| input.attribute("semantic") == Some(semantic));
    let input = inputs
        .next()
        .with_context(|| format!("Missing COLLADA {semantic} input"))?;
    ensure!(
        inputs.next().is_none(),
        "Duplicate COLLADA {semantic} input"
    );
    Ok((
        number(input, "offset", 0)?,
        reference(ids, required(input, "source")?, "source")?,
    ))
}

pub(super) struct Accessor<'a, 'input> {
    pub array: Xml<'a, 'input>,
    pub count: usize,
    pub offset: usize,
    pub stride: usize,
}

impl<'a, 'input> Accessor<'a, 'input> {
    pub(super) fn read(
        source: Xml<'a, 'input>,
        ids: &Ids<'a, 'input>,
        width: usize,
        limit: usize,
    ) -> Result<Self> {
        let accessor = child(source, "technique_common")
            .and_then(|common| child(common, "accessor"))
            .context("Missing COLLADA controller accessor")?;
        let source = required(accessor, "source")?;
        let array = ids
            .get(source.strip_prefix('#').unwrap_or(source))
            .copied()
            .context("Missing COLLADA controller array")?;
        let offset = number(accessor, "offset", 0)?;
        let stride = number(accessor, "stride", 1)?;
        let count = number(accessor, "count", 0)?;
        let declared = number(array, "count", 0)?;
        ensure!(
            (width..=32).contains(&stride)
                && (1..=limit).contains(&count)
                && declared <= PACKED_LIMIT
                && offset
                    .saturating_add((count - 1) * stride)
                    .saturating_add(width)
                    <= declared
                && text(array).split_ascii_whitespace().count() == declared,
            "Invalid COLLADA controller accessor or array size"
        );
        Ok(Self {
            array,
            count,
            offset,
            stride,
        })
    }

    pub(super) fn names(&self) -> Result<Vec<&'a str>> {
        ensure!(
            self.array.has_tag_name("Name_array") || self.array.has_tag_name("IDREF_array"),
            "COLLADA controller name array must contain names or IDREFs"
        );
        self.values(1, |token| {
            token.context("Truncated COLLADA controller name")
        })
    }

    pub(super) fn values<T>(
        &self,
        width: usize,
        read: impl Fn(Option<&'a str>) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut tokens = text(self.array).split_ascii_whitespace().skip(self.offset);
        let mut data = Vec::with_capacity(self.count * width);
        for row in 0..self.count {
            for _ in 0..width {
                data.push(read(tokens.next())?);
            }
            if row + 1 < self.count {
                for _ in width..self.stride {
                    tokens.next();
                }
            }
        }
        Ok(data)
    }
}

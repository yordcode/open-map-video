//! Validate accessor ranges before the glTF readers create typed iterators.
use anyhow::{Context, Result, ensure};
use gltf::{Accessor, Document, accessor::Dimensions, buffer::View};

const MAX_ACCESSOR_ELEMENTS: usize = 3_000_000;
const MAX_SPARSE_ENTRIES: usize = 8_000_000;

fn layout(accessor: &Accessor<'_>) -> (usize, usize, usize) {
    let columns = match accessor.dimensions() {
        Dimensions::Mat2 => 2,
        Dimensions::Mat3 => 3,
        Dimensions::Mat4 => 4,
        _ => {
            return (
                accessor.size(),
                accessor.size(),
                accessor.data_type().size(),
            );
        }
    };
    let column = columns * accessor.data_type().size();
    let stride = column.next_multiple_of(4);
    // glTF permits the last column's trailing padding to be omitted.
    (columns * stride, (columns - 1) * stride + column, 4)
}

fn aligned(view: &View<'_>, offset: usize, component: usize, alignment: usize) -> bool {
    offset.is_multiple_of(component)
        && view
            .offset()
            .checked_add(offset)
            .is_some_and(|absolute| absolute.is_multiple_of(alignment))
}

fn range_end(offset: usize, count: usize, stride: usize, footprint: usize) -> Result<usize> {
    (count - 1)
        .checked_mul(stride)
        .and_then(|n| n.checked_add(footprint))
        .and_then(|n| n.checked_add(offset))
        .context("Accessor size overflow")
}

pub(crate) fn validate(document: &Document, buffers: &[Vec<u8>]) -> Result<()> {
    let mut sparse_budget = MAX_SPARSE_ENTRIES;
    for accessor in document.accessors() {
        let count = accessor.count();
        ensure!(
            (1..=MAX_ACCESSOR_ELEMENTS).contains(&count),
            "Accessor count exceeds budget"
        );
        let component = accessor.data_type().size();
        let (packed_stride, footprint, alignment) = layout(&accessor);
        if let Some(view) = accessor.view() {
            let stride = view.stride().unwrap_or(packed_stride);
            ensure!(
                stride >= packed_stride
                    && stride.is_multiple_of(alignment)
                    && aligned(&view, accessor.offset(), component, alignment),
                "Invalid accessor stride or alignment"
            );
            let end = range_end(accessor.offset(), count, stride, footprint)?;
            ensure!(end <= view.length(), "Accessor exceeds buffer view");
        } else {
            ensure!(
                accessor.sparse().is_some() && accessor.offset() == 0,
                "Accessor without base data requires sparse values and no base offset"
            );
        }

        let Some(sparse) = accessor.sparse() else {
            continue;
        };
        let entries = sparse.count();
        ensure!(
            (1..=count).contains(&entries),
            "Sparse accessor count exceeds base count or is zero"
        );
        sparse_budget = sparse_budget
            .checked_sub(entries)
            .context("Sparse accessor work exceeds budget")?;
        let indices = sparse.indices();
        let index_view = indices.view();
        let width = indices.index_type().size();
        let values = sparse.values();
        let value_view = values.view();
        ensure!(
            index_view.stride().is_none()
                && index_view.target().is_none()
                && value_view.stride().is_none()
                && value_view.target().is_none(),
            "Sparse accessor views must be packed and have no target"
        );
        ensure!(
            aligned(&index_view, indices.offset(), width, width)
                && aligned(&value_view, values.offset(), component, alignment),
            "Misaligned sparse accessor index or value data"
        );
        let index_end = range_end(indices.offset(), entries, width, width)?;
        let value_end = range_end(values.offset(), entries, packed_stride, footprint)?;
        ensure!(
            index_end <= index_view.length() && value_end <= value_view.length(),
            "Sparse accessor data exceeds its buffer view"
        );
        // The common buffer-view check has already proved that the full view fits.
        let start = index_view.offset();
        let bytes =
            &buffers[index_view.buffer().index()][start + indices.offset()..start + index_end];
        let mut previous = None;
        for bytes in bytes.chunks_exact(width) {
            let mut raw = [0; 4];
            raw[..width].copy_from_slice(bytes);
            let index = u32::from_le_bytes(raw) as usize;
            ensure!(
                index < count && previous.is_none_or(|old| index > old),
                "Sparse accessor indices must be strictly increasing and within the base count"
            );
            previous = Some(index);
        }
    }
    Ok(())
}

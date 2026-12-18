use super::spec::Region;
use std::sync::Arc;

// Streaming into a large buffer must not periodically copy and re-upload its
// entire contents. Keep immutable pages over the original snapshot instead.
pub(super) const PAGE: usize = 64 * 1024;
// Keep the most recent full image and a bounded tail of rectangular updates.
// Presentation can skip arbitrary simulation snapshots without losing writes.
#[derive(Clone, Default)]
pub(super) struct Memory {
    pub base: Option<Arc<Vec<u8>>>,
    pub edits: Vec<(Region, Arc<Vec<u8>>)>,
    pub pages: Vec<Option<Arc<Vec<u8>>>>,
    edited: usize,
}
impl Memory {
    pub fn write(
        &mut self,
        r: Region,
        bytes: Vec<u8>,
        size: usize,
        pitch: usize,
        unit: usize,
        buffer: bool,
    ) {
        if bytes.len() == size {
            self.base = Some(Arc::new(bytes));
            self.edits.clear();
            self.pages.clear();
            self.edited = 0;
            return;
        }
        if !self.pages.is_empty()
            || (buffer && size >= 16 * PAGE && bytes.len() >= PAGE && self.edits.is_empty())
        {
            self.pages.resize_with(size.div_ceil(PAGE), || None);
            let mut start = r.x as usize;
            let mut src = bytes.as_slice();
            while !src.is_empty() {
                let i = start / PAGE;
                let offset = start % PAGE;
                let n = (PAGE - offset).min(src.len());
                let end = size.min((i + 1) * PAGE);
                let page = self.pages[i].get_or_insert_with(|| {
                    Arc::new(
                        self.base
                            .as_ref()
                            .map_or_else(|| vec![0; end - i * PAGE], |b| b[i * PAGE..end].to_vec()),
                    )
                });
                Arc::make_mut(page)[offset..offset + n].copy_from_slice(&src[..n]);
                start += n;
                src = &src[n..];
            }
            return;
        }
        self.edited += bytes.len();
        self.edits.push((r, Arc::new(bytes)));
        if self.edited >= size || self.edits.len() >= 256 {
            let base = self.base.get_or_insert_with(|| Arc::new(vec![0; size]));
            let dst = Arc::make_mut(base);
            for (area, data) in self.edits.drain(..) {
                let row = area.width as usize * unit;
                for (dy, src) in data.chunks_exact(row).enumerate() {
                    let start = (area.y as usize + dy) * pitch + area.x as usize * unit;
                    dst[start..start + row].copy_from_slice(src);
                }
            }
            self.edited = 0;
        }
    }
}

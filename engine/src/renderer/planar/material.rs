/// The glass shader opts the mesh into the scheduler. No manually positioned
/// camera or duplicate scene data is needed for an ordinary pane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Basic,
    Custom,
    Glass,
    Skip,
}

impl Kind {
    pub fn from_source(src: &[u8]) -> Self {
        let mut mode = Self::Basic;
        for line in src.split(|c| *c == b'\n').take(8) {
            match line.trim_ascii() {
                b"// whatever:planar-reflection" => return Self::Glass,
                b"// whatever:reflection-fragment" => mode = Self::Custom,
                b"// whatever:reflection-skip" | b"// whatever:depth-read-only"
                    if mode == Self::Basic =>
                {
                    mode = Self::Skip
                }
                _ => {}
            }
        }
        mode
    }
    pub fn reflects(self) -> bool {
        matches!(self, Self::Basic | Self::Custom)
    }
}

#[derive(Default)]
pub(crate) struct Receiver {
    pub binding: Option<wgpu::BindGroup>,
    pub query: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn material_directives_are_per_shader_and_no_glass_recurses() {
        assert_eq!(
            Kind::from_source(b"// whatever:instanced\n// whatever:planar-reflection\r\n"),
            Kind::Glass
        );
        assert_eq!(
            Kind::from_source(b"// whatever:reflection-skip"),
            Kind::Skip
        );
        assert_eq!(
            Kind::from_source(b"// whatever:reflection-fragment"),
            Kind::Custom
        );
        assert_eq!(
            Kind::from_source(b"// whatever:depth-read-only"),
            Kind::Skip
        );
        assert_eq!(
            Kind::from_source(b"// whatever:planar-reflection-unknown"),
            Kind::Basic
        );
        assert!(!Kind::Glass.reflects());
    }
}

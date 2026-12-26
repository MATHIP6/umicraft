// SPDX-License-Identifier: MIT OR Apache-2.0

//! The uniforms of a program as one `std140` block, which both of its shaders
//! declare: OpenGL 2 has loose uniforms, shared between the stages by name.

use super::glsl::GlslError;

/// The type of a uniform: up to four floats or integers, or a 4x4 matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UniformType {
    Float(usize),
    Int(usize),
    Mat4,
}

impl UniformType {
    /// The type called `name` in GLSL.
    pub(super) fn from_glsl(name: &str) -> Option<Self> {
        Some(match name {
            "float" => Self::Float(1),
            "vec2" => Self::Float(2),
            "vec3" => Self::Float(3),
            "vec4" => Self::Float(4),
            "int" => Self::Int(1),
            "ivec2" => Self::Int(2),
            "ivec3" => Self::Int(3),
            "ivec4" => Self::Int(4),
            "mat4" => Self::Mat4,
            _ => return None,
        })
    }

    fn glsl(self) -> &'static str {
        match self {
            Self::Float(1) => "float",
            Self::Float(2) => "vec2",
            Self::Float(3) => "vec3",
            Self::Float(_) => "vec4",
            Self::Int(1) => "int",
            Self::Int(2) => "ivec2",
            Self::Int(3) => "ivec3",
            Self::Int(_) => "ivec4",
            Self::Mat4 => "mat4",
        }
    }

    /// How many numbers it holds.
    fn len(self) -> usize {
        match self {
            Self::Float(count) | Self::Int(count) => count,
            Self::Mat4 => 16,
        }
    }

    /// The `std140` alignment, in numbers of four bytes.
    fn alignment(self) -> usize {
        match self.len() {
            1 => 1,
            2 => 2,
            _ => 4,
        }
    }
}

/// A uniform as a shader declares it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Uniform {
    pub(super) name: String,
    pub(super) ty: UniformType,
    /// The value it is declared with, if any.
    pub(super) initial: Vec<f32>,
}

/// The block: the uniforms and where each one starts, in numbers of four bytes.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct UniformBlock {
    members: Vec<(Uniform, usize)>,
    len: usize,
}

impl UniformBlock {
    /// The block of all the `uniforms`, each name once.
    pub(super) fn new<'a>(
        uniforms: impl IntoIterator<Item = &'a Uniform>,
    ) -> Result<Self, GlslError> {
        let mut block = Self::default();
        for uniform in uniforms {
            if let Some((known, _)) = block.members.iter().find(|(m, _)| m.name == uniform.name) {
                if known.ty != uniform.ty {
                    return Err(GlslError::Mismatch(uniform.name.clone()));
                }
                continue;
            }
            let offset = block.len.next_multiple_of(uniform.ty.alignment());
            block.len = offset + uniform.ty.len();
            block.members.push((uniform.clone(), offset));
        }
        Ok(block)
    }

    /// The declaration of the block.
    pub(super) fn glsl(&self) -> String {
        let members: String = self
            .members
            .iter()
            .map(|(uniform, _)| format!("    {} {};\n", uniform.ty.glsl(), uniform.name))
            .collect();
        format!("layout(std140, set = 0, binding = 0) uniform PostUniforms {{\n{members}}};\n")
    }

    /// The size of the block in bytes.
    pub(super) fn size(&self) -> usize {
        self.len.next_multiple_of(4) * 4
    }

    /// Whether the block has the uniform `name`.
    #[cfg(test)]
    pub(super) fn contains(&self, name: &str) -> bool {
        self.members.iter().any(|(uniform, _)| uniform.name == name)
    }

    /// The bytes of the block. The last of the `values` with the name of a
    /// uniform wins, else the value it is declared with, else zero; a single
    /// number fills a vector (`ShaderManager.parseUniform`).
    pub(super) fn pack(&self, values: &[(&str, &[f32])]) -> Vec<u8> {
        let mut bytes = vec![0; self.size()];
        for (uniform, offset) in &self.members {
            let numbers = values
                .iter()
                .rev()
                .find(|(name, _)| *name == uniform.name)
                .map_or(uniform.initial.as_slice(), |(_, numbers)| numbers);
            for index in 0..uniform.ty.len() {
                let splat = if numbers.len() == 1 { 0 } else { index };
                let number = numbers.get(splat).copied().unwrap_or(0.0);
                let word = match uniform.ty {
                    UniformType::Int(_) => (number as i32).to_ne_bytes(),
                    UniformType::Float(_) | UniformType::Mat4 => number.to_ne_bytes(),
                };
                let at = (offset + index) * 4;
                bytes[at..at + 4].copy_from_slice(&word);
            }
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uniform(name: &str, ty: &str, initial: &[f32]) -> Uniform {
        Uniform {
            name: name.to_owned(),
            ty: UniformType::from_glsl(ty).expect("a type"),
            initial: initial.to_vec(),
        }
    }

    #[test]
    fn the_members_are_aligned_as_std140_asks() {
        let block = UniformBlock::new(&[
            uniform("a", "float", &[]),
            uniform("b", "vec2", &[]),
            uniform("c", "vec3", &[]),
            uniform("d", "float", &[]),
            uniform("m", "mat4", &[]),
            uniform("a", "float", &[]),
        ])
        .expect("the block");
        let offsets: Vec<_> = block.members.iter().map(|(_, offset)| *offset).collect();
        assert_eq!(offsets, [0, 2, 4, 7, 8]);
        assert_eq!(block.size(), 24 * 4);
        let clash = [uniform("a", "float", &[]), uniform("a", "vec2", &[])];
        assert!(UniformBlock::new(&clash).is_err());
    }

    #[test]
    fn the_last_value_wins_over_the_declared_one() {
        let block = UniformBlock::new(&[
            uniform("a", "vec2", &[7.0, 8.0]),
            uniform("b", "vec2", &[]),
            uniform("n", "int", &[]),
        ])
        .expect("the block");
        let pack = |values: &[(&str, &[f32])]| -> Vec<u32> {
            block
                .pack(values)
                .chunks_exact(4)
                .map(|word| u32::from_ne_bytes(word.try_into().expect("four bytes")))
                .collect()
        };
        let float = f32::to_bits;
        assert_eq!(pack(&[])[..2], [float(7.0), float(8.0)]);
        let words = pack(&[
            ("a", &[1.0, 2.0]),
            ("b", &[3.0]),
            ("a", &[4.0, 5.0]),
            ("n", &[6.0]),
        ]);
        assert_eq!(words[..4], [float(4.0), float(5.0), float(3.0), float(3.0)]);
        assert_eq!(words[4], 6);
    }
}

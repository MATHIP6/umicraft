// SPDX-License-Identifier: MIT OR Apache-2.0

//! The files of a post effect: `shaders/post/<name>.json`, the programs it
//! names and their GLSL sources (MCP `ShaderGroup.parseGroup`,
//! `ShaderManager`, `JsonBlendingMode`).

use serde::Deserialize;

use super::PostError;

/// The name of the picture of the game among the targets of an effect.
pub(super) const MAIN_TARGET: &str = "minecraft:main";

/// Where the files of an effect are read from: the resource packs over the
/// user's own game jar. No effect is shipped with the client.
pub trait PostFiles {
    /// The bytes of the file at `path` (`assets/minecraft/...`).
    fn read(&self, path: &str) -> Option<Vec<u8>>;

    /// The picture at `path` as `(rgba, width, height)`.
    fn image(&self, path: &str) -> Option<(Vec<u8>, u32, u32)>;
}

/// A post effect read from its files, ready for `Renderer::set_post_effect`.
#[derive(Debug, Clone, PartialEq)]
pub struct PostEffect {
    /// The extra targets, by name; `None` is the size of the screen.
    pub(super) targets: Vec<(String, Option<(u32, u32)>)>,
    pub(super) passes: Vec<Pass>,
}

/// One full-screen draw of a program.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pass {
    pub(super) program: String,
    pub(super) vertex: String,
    pub(super) fragment: String,
    pub(super) blend: Option<wgpu::BlendState>,
    pub(super) input: String,
    pub(super) output: String,
    pub(super) aux: Vec<Aux>,
    /// The values of the program, then those of the pass, which win.
    pub(super) uniforms: Vec<(String, Vec<f32>)>,
}

/// A second picture a program samples.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Aux {
    pub(super) sampler: String,
    pub(super) source: AuxSource,
}

/// Where a second picture comes from.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum AuxSource {
    /// Another target of the effect.
    Target(String),
    /// `textures/effect/<id>.png`.
    Image {
        rgba: Vec<u8>,
        size: (u32, u32),
        bilinear: bool,
    },
}

#[derive(Deserialize)]
struct ChainJson {
    #[serde(default)]
    targets: Vec<TargetJson>,
    #[serde(default)]
    passes: Vec<PassJson>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TargetJson {
    Name(String),
    Sized {
        name: String,
        width: u32,
        height: u32,
    },
}

#[derive(Deserialize)]
struct PassJson {
    name: String,
    intarget: String,
    outtarget: String,
    #[serde(default)]
    auxtargets: Vec<AuxJson>,
    #[serde(default)]
    uniforms: Vec<UniformJson>,
}

#[derive(Deserialize)]
struct AuxJson {
    name: String,
    id: String,
    #[serde(default)]
    bilinear: bool,
}

#[derive(Deserialize)]
struct UniformJson {
    name: String,
    values: Vec<f32>,
}

#[derive(Deserialize)]
struct ProgramJson {
    vertex: String,
    fragment: String,
    blend: Option<BlendJson>,
    #[serde(default)]
    uniforms: Vec<UniformJson>,
}

#[derive(Deserialize)]
struct BlendJson {
    func: Option<String>,
    srcrgb: Option<String>,
    dstrgb: Option<String>,
    srcalpha: Option<String>,
    dstalpha: Option<String>,
}

impl PostEffect {
    /// Reads `shaders/post/<name>.json` and everything it names from `files`.
    ///
    /// # Errors
    ///
    /// [`PostError`] when a file is missing or malformed, or when a pass names
    /// a target or a uniform that does not exist.
    pub fn load(name: &str, files: &impl PostFiles) -> Result<Self, PostError> {
        let chain: ChainJson = json(files, &format!("post/{name}.json"))?;
        let targets: Vec<_> = chain
            .targets
            .into_iter()
            .map(|target| match target {
                TargetJson::Name(name) => (name, None),
                TargetJson::Sized {
                    name,
                    width,
                    height,
                } => (name, Some((width, height))),
            })
            .collect();
        let known = |name: &str| name == MAIN_TARGET || targets.iter().any(|(t, _)| t == name);
        let passes = chain
            .passes
            .into_iter()
            .map(|pass| read_pass(pass, files, &known))
            .collect::<Result<_, _>>()?;
        Ok(Self { targets, passes })
    }
}

fn read_pass(
    pass: PassJson,
    files: &impl PostFiles,
    known: &impl Fn(&str) -> bool,
) -> Result<Pass, PostError> {
    for target in [&pass.intarget, &pass.outtarget] {
        if !known(target) {
            return Err(PostError::UnknownTarget(target.clone()));
        }
    }
    let program: ProgramJson = json(files, &format!("program/{}.json", pass.name))?;
    let aux = pass
        .auxtargets
        .into_iter()
        .map(|aux| read_aux(aux, files, known))
        .collect::<Result<Vec<_>, _>>()?;
    let feeds_itself =
        |aux: &Aux| matches!(&aux.source, AuxSource::Target(name) if *name == pass.outtarget);
    if pass.intarget == pass.outtarget || aux.iter().any(feeds_itself) {
        return Err(PostError::Feedback(pass.outtarget));
    }
    if let Some(uniform) = pass
        .uniforms
        .iter()
        .find(|uniform| !program.uniforms.iter().any(|u| u.name == uniform.name))
    {
        return Err(PostError::UnknownUniform(uniform.name.clone()));
    }
    Ok(Pass {
        vertex: text(files, &format!("program/{}.vsh", program.vertex))?,
        fragment: text(files, &format!("program/{}.fsh", program.fragment))?,
        blend: program.blend.as_ref().and_then(blend_state),
        program: pass.name,
        input: pass.intarget,
        output: pass.outtarget,
        aux,
        uniforms: program
            .uniforms
            .into_iter()
            .chain(pass.uniforms)
            .map(|uniform| (uniform.name, uniform.values))
            .collect(),
    })
}

fn read_aux(
    aux: AuxJson,
    files: &impl PostFiles,
    known: &impl Fn(&str) -> bool,
) -> Result<Aux, PostError> {
    let source = if known(&aux.id) {
        AuxSource::Target(aux.id)
    } else {
        let path = format!("assets/minecraft/textures/effect/{}.png", aux.id);
        let (rgba, width, height) = files.image(&path).ok_or(PostError::UnknownTarget(aux.id))?;
        AuxSource::Image {
            rgba,
            size: (width, height),
            bilinear: aux.bilinear,
        }
    };
    Ok(Aux {
        sampler: aux.name,
        source,
    })
}

fn text(files: &impl PostFiles, name: &str) -> Result<String, PostError> {
    let bytes = files
        .read(&format!("assets/minecraft/shaders/{name}"))
        .ok_or_else(|| PostError::Missing(name.to_owned()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn json<T: for<'de> Deserialize<'de>>(files: &impl PostFiles, name: &str) -> Result<T, PostError> {
    serde_json::from_str(&text(files, name)?).map_err(|source| PostError::Json {
        file: name.to_owned(),
        source,
    })
}

/// The blending of a program; `None` when it replaces what is there
/// (`JsonBlendingMode.func_148110_a`). The alpha follows the colour unless one
/// of its factors is given.
fn blend_state(blend: &BlendJson) -> Option<wgpu::BlendState> {
    use wgpu::BlendFactor::{One, Zero};

    let factor = |name: &Option<String>, default| name.as_deref().map_or(default, blend_factor);
    let component = |src_factor, dst_factor| wgpu::BlendComponent {
        src_factor,
        dst_factor,
        operation: blend_operation(blend.func.as_deref().unwrap_or("add")),
    };
    let color = component(factor(&blend.srcrgb, One), factor(&blend.dstrgb, Zero));
    let alpha = if blend.srcalpha.is_some() || blend.dstalpha.is_some() {
        component(factor(&blend.srcalpha, One), factor(&blend.dstalpha, Zero))
    } else {
        color
    };
    let state = wgpu::BlendState { color, alpha };
    (state != wgpu::BlendState::REPLACE).then_some(state)
}

fn blend_operation(name: &str) -> wgpu::BlendOperation {
    match name.trim().to_ascii_lowercase().as_str() {
        "subtract" => wgpu::BlendOperation::Subtract,
        "reversesubtract" | "reverse_subtract" => wgpu::BlendOperation::ReverseSubtract,
        "min" => wgpu::BlendOperation::Min,
        "max" => wgpu::BlendOperation::Max,
        _ => wgpu::BlendOperation::Add,
    }
}

/// The factor called `name`; one that is not known counts as `one` (the
/// reference hands an invalid value to OpenGL, which ignores it).
fn blend_factor(name: &str) -> wgpu::BlendFactor {
    let name = name
        .trim()
        .to_ascii_lowercase()
        .replace('_', "")
        .replace("one", "1")
        .replace("zero", "0")
        .replace("minus", "-");
    match name.as_str() {
        "0" => wgpu::BlendFactor::Zero,
        "srccolor" => wgpu::BlendFactor::Src,
        "1-srccolor" => wgpu::BlendFactor::OneMinusSrc,
        "dstcolor" => wgpu::BlendFactor::Dst,
        "1-dstcolor" => wgpu::BlendFactor::OneMinusDst,
        "srcalpha" => wgpu::BlendFactor::SrcAlpha,
        "1-srcalpha" => wgpu::BlendFactor::OneMinusSrcAlpha,
        "dstalpha" => wgpu::BlendFactor::DstAlpha,
        "1-dstalpha" => wgpu::BlendFactor::OneMinusDstAlpha,
        _ => wgpu::BlendFactor::One,
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Files;
    use super::*;

    #[test]
    fn an_effect_is_read_with_its_programs() {
        let effect = PostEffect::load("tint", &Files::tint()).expect("the effect");
        assert_eq!(effect.targets, [("swap".to_owned(), None)]);
        let [tint, copy] = effect.passes.as_slice() else {
            panic!("two passes: {:?}", effect.passes);
        };
        assert_eq!(
            (tint.input.as_str(), tint.output.as_str()),
            (MAIN_TARGET, "swap")
        );
        // The value of the pass comes after that of the program.
        let amounts: Vec<_> = tint.uniforms.iter().map(|(_, values)| values[0]).collect();
        assert_eq!(amounts, [1.0, 0.5]);
        assert_eq!(tint.blend, None);
        assert_eq!(copy.program, "copy");
    }

    #[test]
    fn a_broken_effect_names_what_is_wrong() {
        let load = |chain: &str| {
            PostEffect::load("tint", &Files::tint().with("post/tint.json", chain))
                .expect_err("a broken effect")
                .to_string()
        };
        let pass = |extra: &str| {
            format!(
                r#"{{"targets":["swap"],"passes":[{{"name":"tint",
                "intarget":"minecraft:main","outtarget":"swap"{extra}}}]}}"#
            )
        };
        assert!(load("{").contains("post/tint.json"));
        assert!(
            load(&pass("").replace("\"outtarget\":\"swap\"", "\"outtarget\":\"x\"")).contains('x')
        );
        assert!(load(&pass("").replace("minecraft:main", "swap")).contains("swap"));
        let uniform = r#","uniforms":[{"name":"Nope","values":[1.0]}]"#;
        assert!(load(&pass(uniform)).contains("Nope"));
        let aux = r#","auxtargets":[{"name":"S","id":"nowhere"}]"#;
        assert!(load(&pass(aux)).contains("nowhere"));
        let missing = PostEffect::load("other", &Files::tint());
        assert!(matches!(missing, Err(PostError::Missing(_))));
    }

    #[test]
    fn blending_follows_the_file() {
        let blend =
            |json: &str| blend_state(&serde_json::from_str::<BlendJson>(json).expect("the blend"));
        assert_eq!(blend("{}"), None);
        assert_eq!(
            blend(r#"{"func":"add","srcrgb":"one","dstrgb":"zero"}"#),
            None
        );
        let alpha = blend(r#"{"srcrgb":"srcalpha","dstrgb":"1-srcalpha"}"#).expect("a blend");
        assert_eq!(alpha.color.src_factor, wgpu::BlendFactor::SrcAlpha);
        assert_eq!(alpha.alpha, alpha.color);
        let max = blend(r#"{"func":"max","dstalpha":"one_minus_src_alpha"}"#).expect("a blend");
        assert_eq!(max.color.operation, wgpu::BlendOperation::Max);
        assert_eq!(max.alpha.dst_factor, wgpu::BlendFactor::OneMinusSrcAlpha);
    }
}

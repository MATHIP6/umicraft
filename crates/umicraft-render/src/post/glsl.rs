// SPDX-License-Identifier: MIT OR Apache-2.0

//! Translates the GLSL 1.20 of the post programs into naga modules.
//!
//! naga reads GLSL 4.50 for Vulkan. [`pp_rs`], its own preprocessor, expands
//! the macros; what is left differs by:
//!
//! * `attribute`, `varying` and loose `uniform` declarations, which become a
//!   generated vertex, numbered inputs and outputs, and one uniform block;
//! * `sampler2D`, which is a texture and a sampler here, so a name of one
//!   becomes a pair wherever it is passed on;
//! * `texture2D` and its variants. They read level 0: the targets have no
//!   others, and it needs no derivatives, so it is allowed anywhere;
//! * `gl_FragColor`, and names that became keywords.
//!
//! The first row of a target is the bottom one, as in OpenGL, because the
//! programs count on it (`texCoord.y` grows upwards): the generated vertex
//! shader draws upside down.

use std::fmt::Write;

use pp_rs::pp::Preprocessor;
use pp_rs::token::{Punct, TokenValue};
use thiserror::Error;

use super::uniforms::{Uniform, UniformBlock, UniformType};

/// Why a program could not be translated.
#[derive(Debug, Error)]
pub enum GlslError {
    /// The preprocessor refused the source.
    #[error("preprocessor: {0}")]
    Preprocessor(String),
    /// A declaration this translator does not know.
    #[error("unsupported declaration of {0:?}")]
    Declaration(String),
    /// The two shaders declare the same name with two types.
    #[error("{0:?} has two types")]
    Mismatch(String),
    /// naga refused the translated source.
    #[error("{0}")]
    Compile(String),
}

/// A translated program.
#[derive(Debug)]
pub(super) struct Program {
    pub(super) vertex: naga::Module,
    pub(super) fragment: naga::Module,
    pub(super) uniforms: UniformBlock,
    /// The samplers: the texture of the one at `i` is at binding `1 + 2 * i`,
    /// its sampler right after.
    pub(super) samplers: Vec<String>,
}

/// What the preprocessor knows before the source: the version of the programs,
/// and the extension that gives them `texture2DLodOffset`.
const PRELUDE: &str = "#define __VERSION__ 120\n#define GL_EXT_gpu_shader4 1\n";

/// Names of GLSL 1.20 sources that are keywords of 4.50.
const NEW_KEYWORDS: [&str; 11] = [
    "sample", "smooth", "flat", "patch", "buffer", "shared", "precise", "common", "filter",
    "resource", "texture",
];

/// Translates a program from its `vertex` and `fragment` sources.
pub(super) fn translate(vertex: &str, fragment: &str) -> Result<Program, GlslError> {
    let vertex = Source::parse(vertex)?;
    let fragment = Source::parse(fragment)?;
    // The generated vertex needs the size of the target.
    let out_size = Uniform {
        name: "OutSize".to_owned(),
        ty: UniformType::Float(2),
        initial: Vec::new(),
    };
    let uniforms = UniformBlock::new(
        vertex
            .uniforms
            .iter()
            .chain(&fragment.uniforms)
            .chain([&out_size]),
    )?;
    let mut samplers = vertex.samplers.clone();
    for sampler in &fragment.samplers {
        if !samplers.contains(sampler) {
            samplers.push(sampler.clone());
        }
    }

    let shared = declarations(&uniforms, &samplers);
    let vertex_glsl = vertex_source(&shared, &vertex, &samplers);
    let fragment_glsl = fragment_source(&shared, &fragment, &vertex.varyings, &samplers)?;
    Ok(Program {
        vertex: compile(&vertex_glsl, naga::ShaderStage::Vertex)?,
        fragment: compile(&fragment_glsl, naga::ShaderStage::Fragment)?,
        uniforms,
        samplers,
    })
}

/// A variable: its type and its name.
type Variable = (String, String);

/// A preprocessed source, its global declarations taken out.
#[derive(Debug, Default)]
struct Source {
    uniforms: Vec<Uniform>,
    samplers: Vec<String>,
    varyings: Vec<Variable>,
    attributes: Vec<Variable>,
    body: Vec<TokenValue>,
}

impl Source {
    fn parse(source: &str) -> Result<Self, GlslError> {
        let source = format!("{PRELUDE}{source}");
        let mut tokens = Vec::new();
        for token in Preprocessor::new(&source) {
            let token =
                token.map_err(|(error, _)| GlslError::Preprocessor(format!("{error:?}")))?;
            tokens.push(token.value);
        }

        let mut parsed = Self::default();
        let mut tokens = tokens.into_iter();
        while let Some(token) = tokens.next() {
            match token {
                TokenValue::Version(_) | TokenValue::Extension(_) | TokenValue::Pragma(_) => {}
                TokenValue::Ident(word)
                    if matches!(word.as_str(), "uniform" | "varying" | "attribute") =>
                {
                    let declaration: Vec<_> = tokens
                        .by_ref()
                        .take_while(|token| !is(token, Punct::Semicolon))
                        .collect();
                    parsed.declare(&word, &declaration)?;
                }
                other => parsed.body.push(other),
            }
        }
        Ok(parsed)
    }

    /// Takes `<type> <name> [= <value>], ...` after the qualifier `kind`.
    fn declare(&mut self, kind: &str, declaration: &[TokenValue]) -> Result<(), GlslError> {
        let precision = ["lowp", "mediump", "highp"];
        let mut words = declaration
            .iter()
            .skip_while(|token| precision.iter().any(|word| is_word(token, word)));
        let Some(TokenValue::Ident(ty)) = words.next() else {
            return Err(GlslError::Declaration(kind.to_owned()));
        };
        let rest: Vec<_> = words.cloned().collect();
        for variable in split_commas(&rest) {
            let (name, value) = match variable {
                [TokenValue::Ident(name)] => (name, &[][..]),
                [TokenValue::Ident(name), equal, value @ ..] if is(equal, Punct::Equal) => {
                    (name, value)
                }
                _ => return Err(GlslError::Declaration(ty.clone())),
            };
            match (kind, ty.as_str()) {
                ("varying", _) => self.varyings.push((ty.clone(), name.clone())),
                ("attribute", _) => self.attributes.push((ty.clone(), name.clone())),
                (_, "sampler2D") => self.samplers.push(name.clone()),
                _ => self.uniforms.push(Uniform {
                    name: name.clone(),
                    ty: UniformType::from_glsl(ty)
                        .ok_or_else(|| GlslError::Declaration(name.clone()))?,
                    initial: literals(value),
                }),
            }
        }
        Ok(())
    }
}

/// The numbers of an initial value: `1.8` or `vec3(1.0, -2.0, 0.0)`.
fn literals(value: &[TokenValue]) -> Vec<f32> {
    let mut sign = 1.0;
    let mut numbers = Vec::new();
    for token in value {
        let number = match token {
            TokenValue::Float(float) => float.value,
            TokenValue::Integer(integer) => integer.value as f32,
            _ => {
                sign = if is(token, Punct::Minus) { -1.0 } else { 1.0 };
                continue;
            }
        };
        numbers.push(sign * number);
        sign = 1.0;
    }
    numbers
}

/// The parts of a declaration between the commas outside of parentheses.
fn split_commas(tokens: &[TokenValue]) -> Vec<&[TokenValue]> {
    let mut depth = 0;
    let mut parts = Vec::new();
    let mut start = 0;
    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenValue::Punct(Punct::LeftParen) => depth += 1,
            TokenValue::Punct(Punct::RightParen) => depth -= 1,
            TokenValue::Punct(Punct::Comma) if depth == 0 => {
                parts.push(&tokens[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&tokens[start..]);
    parts
}

fn is(token: &TokenValue, punct: Punct) -> bool {
    *token == TokenValue::Punct(punct)
}

fn is_word(token: &TokenValue, word: &str) -> bool {
    matches!(token, TokenValue::Ident(name) if name == word)
}

/// The version, the uniform block and the samplers, the same in both shaders.
fn declarations(uniforms: &UniformBlock, samplers: &[String]) -> String {
    let mut out = format!("#version 450\n{}", uniforms.glsl());
    for (index, name) in samplers.iter().enumerate() {
        let texture = 1 + 2 * index;
        let sampler = texture + 1;
        // Writing to a `String` cannot fail.
        let _ = writeln!(
            out,
            "layout(set = 0, binding = {texture}) uniform texture2D {name};\n\
             layout(set = 0, binding = {sampler}) uniform sampler {name}_sampler;"
        );
    }
    out
}

/// The vertex shader: the four corners of the target, in its pixels, go
/// through the program, upside down.
fn vertex_source(shared: &str, source: &Source, samplers: &[String]) -> String {
    let mut out = shared.to_owned();
    for (index, (ty, name)) in source.varyings.iter().enumerate() {
        let _ = writeln!(out, "layout(location = {index}) out {ty} {name};");
    }
    let mut position = "";
    for (ty, name) in &source.attributes {
        let _ = writeln!(out, "{ty} {name};");
        if name == "Position" {
            position = "    Position = vec4(corner * OutSize, 0.0, 1.0);\n";
        }
    }
    out.push_str(&body(&source.body, samplers));
    let _ = write!(
        out,
        "\nvoid main() {{\n\
         \x20   vec2 corner = vec2(float(gl_VertexIndex & 1), float(gl_VertexIndex >> 1));\n\
         {position}\
         \x20   program_main();\n\
         \x20   gl_Position = vec4(gl_Position.x, -gl_Position.y, 0.0, gl_Position.w);\n}}\n"
    );
    out
}

/// The fragment shader. `outputs` are the varyings of the vertex shader; one
/// it does not write is undefined in OpenGL and zero here.
fn fragment_source(
    shared: &str,
    source: &Source,
    outputs: &[Variable],
    samplers: &[String],
) -> Result<String, GlslError> {
    let mut out = shared.to_owned();
    out.push_str("layout(location = 0) out vec4 program_color;\n");
    for (ty, name) in &source.varyings {
        let _ = match outputs.iter().position(|(_, output)| output == name) {
            Some(index) if outputs[index].0 == *ty => {
                writeln!(out, "layout(location = {index}) in {ty} {name};")
            }
            Some(_) => return Err(GlslError::Mismatch(name.clone())),
            None => writeln!(out, "{ty} {name};"),
        };
    }
    out.push_str(&body(&source.body, samplers));
    out.push_str("\nvoid main() {\n    program_main();\n}\n");
    Ok(out)
}

/// What the closing parenthesis of a call still needs.
#[derive(Clone, Copy, PartialEq)]
enum Call {
    /// A texture read without a level: the level is added.
    TextureBase,
    /// A texture read that names its level.
    TextureLevel,
    Other,
}

/// Writes the functions of a source, its texture reads and names translated.
fn body(tokens: &[TokenValue], samplers: &[String]) -> String {
    let mut samplers = samplers.to_vec();
    let mut calls = Vec::new();
    let mut opening = Call::Other;
    let mut out = String::new();
    let mut tokens = tokens.iter().peekable();
    while let Some(token) = tokens.next() {
        let first_argument = std::mem::replace(&mut opening, Call::Other);
        match token {
            TokenValue::Ident(word) if word == "sampler2D" => {
                // A parameter: its name stands for the pair from here on.
                if let Some(TokenValue::Ident(name)) = tokens.next() {
                    let _ = write!(out, "texture2D {name}, sampler {name}_sampler ");
                    samplers.push(name.clone());
                }
            }
            TokenValue::Ident(word) if samplers.contains(word) => {
                let pair = format!("{word}, {word}_sampler");
                if first_argument == Call::Other {
                    out.push_str(&pair);
                } else {
                    let _ = write!(out, "sampler2D({pair})");
                }
            }
            TokenValue::Ident(word) => {
                let call = match word.as_str() {
                    "texture2D" => Some(("textureLod", Call::TextureBase)),
                    "texture2DLod" => Some(("textureLod", Call::TextureLevel)),
                    "texture2DLodOffset" => Some(("textureLodOffset", Call::TextureLevel)),
                    _ => None,
                };
                if let Some((name, call)) = call {
                    if tokens.next_if(|next| is(next, Punct::LeftParen)).is_some() {
                        calls.push(call);
                        opening = call;
                    }
                    let _ = write!(out, "{name}(");
                } else {
                    out.push_str(renamed(word));
                    if NEW_KEYWORDS.contains(&word.as_str()) {
                        out.push_str("_name");
                    }
                    out.push(' ');
                }
            }
            TokenValue::Punct(punct) => {
                match punct {
                    Punct::LeftParen => calls.push(Call::Other),
                    Punct::RightParen => out.push_str(match calls.pop() {
                        Some(Call::TextureBase) => ", 0.0",
                        _ => "",
                    }),
                    _ => {}
                }
                out.push_str(symbol(*punct));
                if matches!(
                    punct,
                    Punct::Semicolon | Punct::LeftBrace | Punct::RightBrace
                ) {
                    out.push('\n');
                }
            }
            TokenValue::Integer(integer) => {
                let suffix = if integer.signed { "" } else { "u" };
                let _ = write!(out, "{}{suffix} ", integer.value);
            }
            TokenValue::Float(float) => {
                let _ = write!(out, "{:?} ", float.value);
            }
            TokenValue::Version(_) | TokenValue::Extension(_) | TokenValue::Pragma(_) => {}
        }
    }
    out
}

/// The name a word of the program has in the translation.
fn renamed(word: &str) -> &str {
    match word {
        "main" => "program_main",
        "gl_FragColor" => "program_color",
        other => other,
    }
}

fn symbol(punct: Punct) -> &'static str {
    match punct {
        Punct::AddAssign => "+=",
        Punct::SubAssign => "-=",
        Punct::MulAssign => "*=",
        Punct::DivAssign => "/=",
        Punct::ModAssign => "%=",
        Punct::LeftShiftAssign => "<<=",
        Punct::RightShiftAssign => ">>=",
        Punct::AndAssign => "&=",
        Punct::XorAssign => "^=",
        Punct::OrAssign => "|=",
        Punct::Increment => "++",
        Punct::Decrement => "--",
        Punct::LogicalAnd => "&&",
        Punct::LogicalOr => "||",
        Punct::LogicalXor => "^^",
        Punct::LessEqual => "<=",
        Punct::GreaterEqual => ">=",
        Punct::EqualEqual => "==",
        Punct::NotEqual => "!=",
        Punct::LeftShift => "<<",
        Punct::RightShift => ">>",
        Punct::LeftBrace => "{",
        Punct::RightBrace => "}",
        Punct::LeftParen => "(",
        Punct::RightParen => ")",
        Punct::LeftBracket => "[",
        Punct::RightBracket => "]",
        Punct::LeftAngle => "<",
        Punct::RightAngle => ">",
        Punct::Semicolon => ";",
        Punct::Comma => ", ",
        Punct::Colon => ":",
        Punct::Dot => ".",
        Punct::Equal => "=",
        Punct::Bang => "!",
        // The spaces keep `a - -b` from becoming a decrement.
        Punct::Minus => " - ",
        Punct::Tilde => "~",
        Punct::Plus => " + ",
        Punct::Star => "*",
        Punct::Slash => "/",
        Punct::Percent => "%",
        Punct::Pipe => "|",
        Punct::Caret => "^",
        Punct::Ampersand => "&",
        Punct::Question => "?",
    }
}

/// Parses and validates a translated source, so that a broken pack is an error
/// here and not a panic of the graphics device.
fn compile(source: &str, stage: naga::ShaderStage) -> Result<naga::Module, GlslError> {
    let options = naga::front::glsl::Options::from(stage);
    let module = naga::front::glsl::Frontend::default()
        .parse(&options, source)
        .map_err(|error| GlslError::Compile(error.emit_to_string(source)))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .map_err(|error| GlslError::Compile(error.emit_to_string(source)))?;
    Ok(module)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERTEX: &str = "#version 120\nattribute vec4 Position;\nuniform mat4 ProjMat;\n\
        uniform vec2 OutSize;\nvarying vec2 texCoord;\nvoid main() {\n\
        gl_Position = ProjMat * vec4(Position.xy, 0.0, 1.0);\n\
        texCoord = Position.xy / OutSize;\ntexCoord.y = 1.0 - texCoord.y;\n}\n";

    fn fragment(source: &str) -> Result<Program, GlslError> {
        translate(VERTEX, source)
    }

    #[test]
    fn loose_uniforms_become_one_block() {
        let program = fragment(
            "#version 120\nuniform sampler2D DiffuseSampler;\nuniform vec3 Gray = vec3(0.3, -0.5, 1);\n\
             uniform float A, B = 2.0;\nvarying vec2 texCoord;\nvoid main() {\n\
             gl_FragColor = vec4(texture2D(DiffuseSampler, texCoord).rgb * Gray * A * B, 1.0);\n}\n",
        )
        .expect("the program");
        assert_eq!(program.samplers, ["DiffuseSampler"]);
        for name in ["ProjMat", "OutSize", "Gray", "A", "B"] {
            assert!(program.uniforms.contains(name), "{name}");
        }
        let gray = Source::parse("uniform vec3 Gray = vec3(0.3, -0.5, 1);").expect("a source");
        assert_eq!(gray.uniforms[0].initial, [0.3, -0.5, 1.0]);
    }

    #[test]
    fn a_sampler_can_be_passed_to_a_function_and_through_a_macro() {
        fragment(
            "#version 120\n#extension GL_EXT_gpu_shader4 : enable\n\
             uniform sampler2D DiffuseSampler;\nvarying vec2 texCoord;\n\
             #define Tex(t, p) texture2D(t, p)\n\
             #if __VERSION__ >= 130\n#define Off(t, p, o) broken\n\
             #elif defined(GL_EXT_gpu_shader4)\n\
             #define Off(t, p, o) texture2DLodOffset(t, p, 0.0, o)\n#endif\n\
             vec4 read(sampler2D tex, vec2 at) { return Tex(tex, at) + Off(tex, at, ivec2(1, 0)); }\n\
             void main() { gl_FragColor = read(DiffuseSampler, texCoord); }\n",
        )
        .expect("the program");
    }

    #[test]
    fn names_that_became_keywords_are_renamed() {
        fragment(
            "#version 120\nuniform sampler2D DiffuseSampler;\nvarying vec2 texCoord;\n\
             varying vec2 never;\nvoid main() {\nvec4 sum = vec4(0.0);\n\
             for (float r = -2.0; r <= 2.0; r += 1.0) {\n\
             vec4 sample = texture2D(DiffuseSampler, texCoord + never * r);\n\
             if (sample.a != 0) { sum += texture2D(DiffuseSampler, sample.xy); }\n}\n\
             gl_FragColor = sum;\n}\n",
        )
        .expect("the program");
    }

    #[test]
    fn a_source_that_does_not_compile_is_an_error() {
        let error = |source: &str| fragment(source).expect_err("an error");
        assert!(matches!(
            error("void main() { nope(); }"),
            GlslError::Compile(_)
        ));
        assert!(matches!(
            error("#if 1\nvoid main() {}"),
            GlslError::Preprocessor(_)
        ));
        assert!(matches!(
            error("uniform mat3 M; void main() {}"),
            GlslError::Declaration(_)
        ));
        assert!(matches!(
            error("varying vec3 texCoord; void main() {}"),
            GlslError::Mismatch(_)
        ));
    }
}

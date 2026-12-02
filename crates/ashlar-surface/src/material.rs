use std::{borrow::Cow, collections::BTreeMap};

use serde::{Deserialize, Serialize};

use crate::{ValidationError, name, require};

/// A value bound to a material graph parameter.
///
/// One type on both sides of the join: a definition and a binding write it,
/// and a graph's exposed parameter holds it as its default. `Int` and `Bool`
/// are authoring conveniences — a count, a seed or a switch — and what a graph
/// makes of them is the graph engine's business.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ParamValue {
    /// One unitless channel.
    Float(f32),
    /// Linear RGB, which inside a graph is never sRGB.
    Color([f32; 3]),
    /// A count, a seed or an integer period.
    Int(i32),
    /// A switch between two branches of a graph.
    Bool(bool),
}

impl ParamValue {
    /// Whether every floating-point component is finite.
    ///
    /// A non-finite parameter poisons every texel it reaches, so validation
    /// rejects it at the definition rather than at the bake.
    pub fn is_finite(&self) -> bool {
        match self {
            Self::Float(value) => value.is_finite(),
            Self::Color(value) => value.iter().all(|c| c.is_finite()),
            Self::Int(_) | Self::Bool(_) => true,
        }
    }

    /// The variant tag and the bits behind it, so two values can be compared
    /// and hashed where `f32` cannot.
    ///
    /// Tagged, so that a `Float` and an `Int` holding the same bits are two
    /// values, and by bits rather than by value, so that the answer is a total
    /// order. [`Binding`] is what wants it.
    fn bits(self) -> (u8, [u32; 3]) {
        match self {
            Self::Float(value) => (0, [value.to_bits(), 0, 0]),
            Self::Color(value) => (1, value.map(f32::to_bits)),
            Self::Int(value) => (2, [value.cast_unsigned(), 0, 0]),
            Self::Bool(value) => (3, [u32::from(value), 0, 0]),
        }
    }
}

/// One material slot's binding: the material key, and the graph parameters this
/// binding overrides on it.
///
/// A slot named a key and nothing else until per-instance overrides existed,
/// and most slots still do, so both forms are one form here: a bare string
/// where nothing is overridden, and `(material: "...", params: {...})` where
/// something is. A library written before this type existed reads unchanged,
/// and a binding that overrides nothing writes itself back as the string it
/// was.
///
/// What may be overridden is the parameters of the *graph* a
/// [`Surface::Graph`] or [`Surface::Shader`] names, which is what makes a
/// per-building seed or tint one material key instead of one key per building.
/// [`MaterialLibrary::check_for`] refuses an override on a surface that names
/// no graph; whether the names it sets are parameters that graph actually
/// declares is a question this crate cannot answer, because a graph lives in a
/// crate beside this one — the adapter that holds both checks it, by the same
/// path.
#[derive(Clone, Debug)]
pub struct Binding {
    /// Content key of a definition in a [`MaterialLibrary`].
    pub material: String,
    /// Values written over the graph parameters the definition's surface binds.
    /// Empty for the ordinary slot that names a material and nothing else.
    pub params: BTreeMap<String, ParamValue>,
}

impl Binding {
    /// Bind a material, overriding nothing.
    pub fn new(material: impl Into<String>) -> Self {
        Self {
            material: material.into(),
            params: BTreeMap::new(),
        }
    }

    /// Override one graph parameter on this binding.
    #[must_use]
    pub fn param(mut self, name: impl Into<String>, value: ParamValue) -> Self {
        self.params.insert(name.into(), value);
        self
    }

    /// Whether this binding overrides nothing, and so is the material key alone.
    pub fn is_plain(&self) -> bool {
        self.params.is_empty()
    }

    /// The material key and every override as one comparable, hashable value.
    ///
    /// The *bits* of each parameter rather than the value, because a binding
    /// is what a renderer keys its materials by and `f32` is not [`Eq`]. That
    /// is conservative in exactly one direction: `0.0` and `-0.0` are one
    /// picture and two bindings, which costs a duplicate texture set and never
    /// hands a wall somebody else's texels. A non-finite value never arrives,
    /// because validation refuses one.
    fn order(&self) -> impl Iterator<Item = (&str, (u8, [u32; 3]))> {
        self.params
            .iter()
            .map(|(name, value)| (name.as_str(), value.bits()))
    }
}

impl PartialEq for Binding {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for Binding {}

impl PartialOrd for Binding {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Binding {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.material
            .cmp(&other.material)
            .then_with(|| self.order().cmp(other.order()))
    }
}

impl std::hash::Hash for Binding {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.material.hash(state);
        self.params.len().hash(state);
        for entry in self.order() {
            entry.hash(state);
        }
    }
}

impl std::fmt::Display for Binding {
    /// The material key alone where nothing is overridden, and the key with its
    /// overrides after it otherwise: `metro:stone {variation: 0.37}`.
    ///
    /// For a log line and the context of an error — a message about "material
    /// metro:stone" is ambiguous in a block of three buildings wearing one key
    /// — rather than for a document. The interchange form is
    /// [`Serialize`](serde::Serialize)'s.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.material)?;
        if self.params.is_empty() {
            return Ok(());
        }
        formatter.write_str(" {")?;
        for (index, (name, value)) in self.params.iter().enumerate() {
            if index > 0 {
                formatter.write_str(", ")?;
            }
            write!(formatter, "{name}: ")?;
            match value {
                ParamValue::Float(value) => write!(formatter, "{value}")?,
                ParamValue::Color([r, g, b]) => write!(formatter, "({r}, {g}, {b})")?,
                ParamValue::Int(value) => write!(formatter, "{value}")?,
                ParamValue::Bool(value) => write!(formatter, "{value}")?,
            }
        }
        formatter.write_str("}")
    }
}

impl From<&str> for Binding {
    fn from(material: &str) -> Self {
        Self::new(material)
    }
}

impl From<String> for Binding {
    fn from(material: String) -> Self {
        Self::new(material)
    }
}

impl Serialize for Binding {
    /// The key alone where nothing is overridden, and a struct where something
    /// is, which is what makes this backward compatible in both directions: a
    /// recipe that overrides nothing is byte for byte the recipe it was.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;

        if self.params.is_empty() {
            return serializer.serialize_str(&self.material);
        }
        let mut binding = serializer.serialize_struct("Binding", 2)?;
        binding.serialize_field("material", &self.material)?;
        binding.serialize_field("params", &self.params)?;
        binding.end()
    }
}

impl<'de> Deserialize<'de> for Binding {
    /// Either form, told apart by what the document holds rather than by a tag.
    ///
    /// Hand-written rather than `#[serde(untagged)]` because untagged buffers
    /// the whole value and answers "data did not match any variant" for every
    /// mistake inside it, and a misspelled field in a hand-edited recipe should
    /// name the field.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(BindingVisitor)
    }
}

/// The visitor behind [`Binding`]'s two forms.
struct BindingVisitor;

impl<'de> serde::de::Visitor<'de> for BindingVisitor {
    type Value = Binding;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("a material key, or a binding of a key and its parameter overrides")
    }

    fn visit_str<E: serde::de::Error>(self, material: &str) -> Result<Self::Value, E> {
        Ok(Binding::new(material))
    }

    fn visit_string<E: serde::de::Error>(self, material: String) -> Result<Self::Value, E> {
        Ok(Binding::new(material))
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        use serde::de::Error;

        let mut material: Option<String> = None;
        let mut params: Option<BTreeMap<String, ParamValue>> = None;
        while let Some(field) = map.next_key::<String>()? {
            match field.as_str() {
                "material" => {
                    if material.is_some() {
                        return Err(A::Error::duplicate_field("material"));
                    }
                    material = Some(map.next_value()?);
                }
                "params" => {
                    if params.is_some() {
                        return Err(A::Error::duplicate_field("params"));
                    }
                    params = Some(map.next_value()?);
                }
                other => {
                    return Err(A::Error::unknown_field(other, &["material", "params"]));
                }
            }
        }
        Ok(Binding {
            material: material.ok_or_else(|| A::Error::missing_field("material"))?,
            params: params.unwrap_or_default(),
        })
    }
}

/// A graph, its parameter values and a resolution: everything a bake needs.
///
/// The same request produces the shipped files and the images a
/// [`Surface::Graph`] definition creates at registration, so a texture set can
/// move between disk and memory without changing how it looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bake {
    /// Content key of the graph in a material graph library.
    pub graph: String,
    /// Values for the graph's exposed parameters; absent names keep their defaults.
    #[serde(default)]
    pub params: BTreeMap<String, ParamValue>,
    /// Edge length of the baked maps in texels, a power of two in 256..=4096.
    pub resolution: u32,
}

/// Where a material's varying detail comes from: nowhere, files, a graph, or a
/// shader.
///
/// Constants live on [`MaterialDefinition`] in every case; this only says how
/// the per-texel part is produced. Moving a surface between files, a graph and
/// a live shader is a change of variant here and nothing in a recipe.
///
/// A game ships [`Plain`](Self::Plain) and [`Files`](Self::Files): the content
/// step (`ashlar-content`) turns every [`Graph`](Self::Graph) into `Files`, and
/// the default-feature `ashlar-bevy` draws nothing else. `Graph` and
/// [`Shader`](Self::Shader) name a material graph, so drawing one needs the
/// graph engine a tool links.
///
/// `deny_unknown_fields` is a container attribute that serde applies to the
/// struct variants below, so a misspelled map key in a hand-edited library is a
/// parse error naming the field rather than a surface that silently names no
/// maps at all: the strictness the three flat keys carried before.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Surface {
    /// Constants only: glass, lights and trim need no maps.
    #[default]
    Plain,
    /// Texture files on disk, painted by hand or baked by the content step.
    /// Keys are paths under the asset root.
    Files {
        /// sRGB base colour texture, multiplied by [`MaterialDefinition::base_color`].
        #[serde(default)]
        base_color: Option<String>,
        /// Linear tangent-space normal map. Its green channel is read in the
        /// bake's convention, which points down a rising image row, exactly
        /// when `baked_from` is present, and as OpenGL's +Y when it is not. So
        /// a map an export wrote keeps its `baked_from`, and a painted map
        /// leaves it out.
        #[serde(default)]
        normal: Option<String>,
        /// Linear packed occlusion, roughness and metallic texture.
        #[serde(default)]
        orm: Option<String>,
        /// Linear height field in 0..=1, the same one the normal was derived from.
        #[serde(default)]
        height: Option<String>,
        /// Linear emitted RGB, multiplied by [`MaterialDefinition::emissive`].
        /// That constant defaults to zero, so a surface naming this map and
        /// leaving the constant alone emits nothing.
        #[serde(default)]
        emissive: Option<String>,
        /// Present when a bake wrote these files, so the step can be re-run and
        /// a reviewer can see where a file came from. It is also what says the
        /// normal map is in the bake's convention, so dropping it from an
        /// exported library inverts the normal map's green channel.
        #[serde(default)]
        baked_from: Option<Bake>,
    },
    /// A material graph, baked into images in memory when the material is
    /// registered, never touching disk.
    ///
    /// The same textures the content step writes for the same [`Bake`], so a
    /// `Graph` surface in a tool and its `Files` twin in a game look the same.
    /// It is how a library is authored, and the tool's variety path: a
    /// per-building seed or tint costs no files.
    Graph(Bake),
    /// A material graph compiled into a shader when the material is registered.
    ///
    /// What a texture cannot have: parameters that change per frame, time,
    /// world position, or the faces a cutter made.
    Shader {
        /// Content key of the graph in a material graph library.
        graph: String,
        /// Values for the graph's exposed parameters; absent names keep their defaults.
        #[serde(default)]
        params: BTreeMap<String, ParamValue>,
    },
}

/// Geometry scattered from the same material graph the surface is made of.
///
/// A material graph may declare *strand layers* beside its PBR output — grass,
/// fur, moss fibre, carpet pile — and this is a definition asking for them. It
/// names layers rather than describing them, for the same reason a
/// [`Surface::Graph`] names a graph: what a blade is made of belongs to the
/// graph, and what a *surface* decides is whether to grow any and how far away
/// to stop.
///
/// It is an [`Option`] on [`MaterialDefinition`] and defaults to nothing, so
/// every library written before strands existed reads and writes back
/// unchanged. This crate never learns what a layer is: the names are checked
/// against the graph by the adapter that holds both libraries, exactly as an
/// instance's parameter overrides are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StrandSettings {
    /// Which of the graph's strand layers to build, by the names it declares
    /// them under.
    ///
    /// A layer the graph does not declare is a startup error naming the
    /// material, not a surface that quietly grows nothing.
    pub layers: Vec<String>,
    /// Where each level of detail gives way to the next, in metres from the
    /// camera, nearest first.
    ///
    /// Stored here and read by the renderer: the geometry of a level is built
    /// from the same set whatever the distances say, so changing one is a
    /// visibility range and not a rebuild. An empty list is one level that is
    /// always drawn.
    pub lod_metres: Vec<f32>,
    /// What fraction of each layer's strands to grow, in `0..=1`.
    ///
    /// The level-of-detail cut applied at full detail: a lawn authored at
    /// sixteen thousand blades a square metre is the same lawn at a quarter of
    /// them, and this is where a scene that cannot afford the first says so.
    /// It keeps a *prefix* of the set rather than thinning it randomly, so
    /// lowering it removes blades and never moves the ones that stay.
    pub density: f32,
    /// Whether the strands cast shadows.
    ///
    /// On by default, and worth turning off on a dense layer: a blade is
    /// thinner than a shadow texel, so what a lawn contributes to a shadow map
    /// is mostly aliasing, and the layer's own root occlusion is what actually
    /// puts the dark at the bottom of it.
    pub cast_shadows: bool,
    /// Where the last band of real strands gives way to *cards*, in metres.
    ///
    /// A card is a picture of a tuft on a crossed quad, and this is how far out
    /// they are drawn to. It has to be past the last
    /// [`Self::lod_metres`] entry, because a card is the level after the
    /// thinnest strands rather than a level beside them, and there has to be
    /// such an entry for it to take over from; validation says both by path.
    ///
    /// `None` is what a library written before cards existed carries: past the
    /// last distance there is no geometry at all, and what the camera sees is
    /// the relief the same strands were splatted into. That is still what
    /// happens past this distance; what this buys is the band in between, where
    /// a tuft is worth a quad and no longer worth a hundred blades.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_metres: Option<f32>,
    /// The baked set these layers are grown from, as a content key an IO
    /// adapter resolves.
    ///
    /// What [`Surface::Files`] is to a wall, this is to a lawn: one file,
    /// written by a content step, holding every layer [`Self::layers`] names,
    /// so that a game grows grass without carrying the graph engine that
    /// scattered it. One key rather than one per layer, because the layers of
    /// one definition are grown together and shipped together — the file's own
    /// directory is what finds a layer inside it.
    ///
    /// `None` is what a library written before this field existed carries, and
    /// what a definition grown by a *tool* carries: the preview and the content
    /// steps hold the graph library, so they scatter the set rather than
    /// reading one. A game has neither, so a definition it draws names this and
    /// the adapter opens it before the window does.
    ///
    /// Skipped when absent, which is what keeps every library written before it
    /// byte for byte the library it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baked_set: Option<String>,
}

impl Default for StrandSettings {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            lod_metres: Vec::new(),
            density: 1.0,
            cast_shadows: true,
            card_metres: None,
            baked_set: None,
        }
    }
}

impl StrandSettings {
    /// Grow the named layers, at full density and with shadows on.
    pub fn new<I, S>(layers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            layers: layers.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Set where each level of detail gives way to the next, nearest first.
    #[must_use]
    pub fn lod_metres(mut self, metres: impl IntoIterator<Item = f32>) -> Self {
        self.lod_metres = metres.into_iter().collect();
        self
    }

    /// Set what fraction of each layer to grow.
    #[must_use]
    pub fn density(mut self, density: f32) -> Self {
        self.density = density;
        self
    }

    /// Set whether the strands cast shadows.
    #[must_use]
    pub fn cast_shadows(mut self, cast: bool) -> Self {
        self.cast_shadows = cast;
        self
    }

    /// Set how far out cards are drawn, past the last level-of-detail distance.
    #[must_use]
    pub fn card_metres(mut self, metres: f32) -> Self {
        self.card_metres = Some(metres);
        self
    }

    /// Name the baked set file these layers are grown from.
    #[must_use]
    pub fn baked_set(mut self, key: impl Into<String>) -> Self {
        self.baked_set = Some(key.into());
        self
    }

    /// Check the layer names, the density and the level-of-detail distances.
    ///
    /// What this cannot check is whether the graph declares those layers, which
    /// is the adapter's half: a graph lives in a crate beside this one.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            !self.layers.is_empty(),
            &format!("{path}.layers"),
            "a strand setting that names no layer grows nothing; leave `strands` out instead",
        )?;
        for (index, layer) in self.layers.iter().enumerate() {
            name(layer, &format!("{path}.layers[{index}]"))?;
            require(
                !self.layers[..index].contains(layer),
                &format!("{path}.layers[{index}]"),
                &format!("layer {layer:?} is named twice, and would be grown twice"),
            )?;
        }
        require(
            self.density.is_finite() && (0.0..=1.0).contains(&self.density),
            &format!("{path}.density"),
            "density must be finite in 0..=1",
        )?;
        let mut previous = 0.0_f32;
        for (index, metres) in self.lod_metres.iter().enumerate() {
            require(
                metres.is_finite() && *metres > previous,
                &format!("{path}.lod_metres[{index}]"),
                "level-of-detail distances must be finite and increase away from the camera",
            )?;
            previous = *metres;
        }
        if let Some(cards) = self.card_metres {
            // The same rule the distances above are held to, continued: a card
            // is the level *after* the thinnest strands, so a card distance
            // inside the strand bands would draw a picture of a tuft in front
            // of the tuft it is a picture of.
            require(
                cards.is_finite() && cards > previous,
                &format!("{path}.card_metres"),
                "a card distance is where the last band of strands gives way, so it must be \
                 finite and further than every level-of-detail distance",
            )?;
            // And there has to be a band for it to give way from. A layer that
            // names no distance is drawn at full detail however far away it is,
            // so a card level behind it would stand a picture of a tuft inside
            // the tuft itself.
            require(
                !self.lod_metres.is_empty(),
                &format!("{path}.card_metres"),
                "cards take over from the last level of detail, so a layer that asks for them \
                 has to name at least one `lod_metres` distance",
            )?;
        }
        // The same rule every other content key in this file is held to, and
        // the same reason: a key is resolved by an adapter against an asset
        // root, so a blank one or one with a separator in the wrong place is a
        // startup failure with nothing in it to search for.
        if let Some(key) = &self.baked_set {
            name(key, &format!("{path}.baked_set"))?;
        }
        Ok(())
    }
}

impl Surface {
    /// Whether this surface names a material graph a strand layer could be
    /// scattered from.
    ///
    /// `Graph` and `Shader` name one outright. A `Files` surface names one
    /// through `baked_from`, which is provenance rather than a dependency for
    /// its *texels* — the files it names are what load — but is the graph a
    /// strand layer belongs to all the same, and the only way a shipped library
    /// can grow one.
    pub fn graph(&self) -> Option<&str> {
        match self {
            Self::Shader { graph, .. } => Some(graph),
            Self::Graph(bake)
            | Self::Files {
                baked_from: Some(bake),
                ..
            } => Some(&bake.graph),
            Self::Plain | Self::Files { .. } => None,
        }
    }

    /// The five maps paired with the field each is authored under, or `None`
    /// when this surface names no files.
    ///
    /// Destructured exhaustively on purpose: a sixth map added to the variant
    /// stops compiling here rather than going missing from preflight,
    /// validation and [`Surface::texture_keys`] in silence.
    fn maps(&self) -> Option<[(&'static str, Option<&str>); 5]> {
        match self {
            Self::Files {
                base_color,
                normal,
                orm,
                height,
                emissive,
                baked_from: _,
            } => Some([
                ("base_color", base_color.as_deref()),
                ("normal", normal.as_deref()),
                ("orm", orm.as_deref()),
                ("height", height.as_deref()),
                ("emissive", emissive.as_deref()),
            ]),
            Self::Plain | Self::Graph(_) | Self::Shader { .. } => None,
        }
    }

    /// Texture keys for preflight loading; empty unless this is [`Surface::Files`].
    ///
    /// No filesystem assumptions in the domain: these are the keys an adapter
    /// resolves, in the order base colour, normal, ORM, height, emissive.
    pub fn texture_keys(&self) -> impl Iterator<Item = &str> {
        self.maps().into_iter().flatten().filter_map(|(_, key)| key)
    }

    /// The graph parameters this surface binds, where it names a graph.
    ///
    /// `None` for `Plain` and `Files`, and for `Files` that is a
    /// decision rather than an omission: its `baked_from` is provenance rather
    /// than a request — the files it names are what load — so there is nothing
    /// there for an instance to override.
    pub fn params(&self) -> Option<&BTreeMap<String, ParamValue>> {
        match self {
            Self::Graph(bake) => Some(&bake.params),
            Self::Shader { params, .. } => Some(params),
            Self::Plain | Self::Files { .. } => None,
        }
    }

    /// This surface with `overrides` written over the parameter values it binds.
    ///
    /// The same graph, the same resolution and the same everything else: an
    /// override names a value and never a graph, which is what keeps a
    /// per-instance override one material key rather than a second definition.
    /// `None` where this surface names no graph, which a caller reports by the
    /// path of the binding that asked.
    pub fn with_params(&self, overrides: &BTreeMap<String, ParamValue>) -> Option<Self> {
        let merged = |params: &BTreeMap<String, ParamValue>| {
            let mut params = params.clone();
            params.extend(overrides.iter().map(|(name, value)| (name.clone(), *value)));
            params
        };
        match self {
            Self::Graph(bake) => Some(Self::Graph(Bake {
                params: merged(&bake.params),
                ..bake.clone()
            })),
            Self::Shader { graph, params } => Some(Self::Shader {
                graph: graph.clone(),
                params: merged(params),
            }),
            Self::Plain | Self::Files { .. } => None,
        }
    }

    /// What this surface is called in a message about it.
    fn label(&self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::Files { .. } => "Files",
            Self::Graph(_) => "Graph",
            Self::Shader { .. } => "Shader",
        }
    }

    /// Check the keys, graph names, parameters and bake resolution this surface names.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        for (field, key) in self.maps().into_iter().flatten() {
            if let Some(key) = key {
                name(key, &format!("{path}.{field}"))?;
            }
        }
        match self {
            Self::Plain => Ok(()),
            Self::Files { baked_from, .. } => match baked_from {
                Some(bake) => check_bake(bake, &format!("{path}.baked_from")),
                None => Ok(()),
            },
            Self::Graph(bake) => check_bake(bake, path),
            Self::Shader { graph, params } => check_graph(graph, params, path),
        }
    }
}

/// A bake is a graph request plus a resolution the bake pipeline can rasterise.
fn check_bake(bake: &Bake, path: &str) -> Result<(), ValidationError> {
    check_graph(&bake.graph, &bake.params, path)?;
    require(
        bake.resolution.is_power_of_two() && (256..=4096).contains(&bake.resolution),
        &format!("{path}.resolution"),
        "bake resolution must be a power of two in 256..=4096",
    )
}

/// The half a shader surface shares with a bake: a named graph and finite parameters.
fn check_graph(
    graph: &str,
    params: &BTreeMap<String, ParamValue>,
    path: &str,
) -> Result<(), ValidationError> {
    name(graph, &format!("{path}.graph"))?;
    for (key, value) in params {
        // The key is in the path even when it is the key that is wrong: a
        // blank name is impossible to find in a large map without it.
        name(key, &format!("{path}.params[{key}]"))?;
        require(
            value.is_finite(),
            &format!("{path}.params[{key}]"),
            "parameter value must be finite",
        )?;
    }
    Ok(())
}

/// How a surface treats the alpha of its base colour.
///
/// Two answers and no third: a surface is drawn solid, or cut out where its
/// alpha falls under a line. Blending is deliberately not one of them (ADR
/// 0007): sorted transparency is a renderer's problem rather than a
/// material's, and a cut-out keeps depth writes, shadows and the prepass
/// working, which every foliage path worth shipping needs. Non-exhaustive so
/// that answer can change without breaking a caller's match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub enum Alpha {
    /// Drawn solid whatever the base colour's alpha says, which is what every
    /// library written before cut-outs existed means.
    #[default]
    Opaque,
    /// Discarded where the base colour's alpha is under `cutoff`, and solid
    /// everywhere else.
    Mask {
        /// The alpha a fragment has to reach to be drawn, strictly inside
        /// `0..1`: at zero nothing is cut and at one everything short of full
        /// alpha is, and neither is a cut-out anybody meant.
        cutoff: f32,
    },
}

impl Alpha {
    /// Whether this is [`Alpha::Opaque`], which is what a definition leaves out
    /// of its serialised form.
    pub fn is_opaque(&self) -> bool {
        matches!(self, Self::Opaque)
    }

    /// The cutoff of a [`Alpha::Mask`], or `None` for a surface drawn solid.
    pub fn cutoff(&self) -> Option<f32> {
        match self {
            Self::Opaque => None,
            Self::Mask { cutoff } => Some(*cutoff),
        }
    }
}

/// Reading a surface's maps so that their repeat does not show.
///
/// A baked set repeats every [`MaterialDefinition::tile_metres`], and down a
/// long wall the same stain comes round every two metres. With this set, a
/// renderer reads the maps through a random lattice, each cell of it offset
/// into the texture by a hash of its own, and multiplies the albedo by a slow
/// variation in world space so a whole facade is not one flat tone.
/// `ashlar-bevy` draws such a definition as its `AntiTilingMaterial`; the
/// crate that draws it owns the details.
///
/// Advisory, like the rest of a definition's rendering fields: the maps and
/// the bake are unchanged, so a renderer that knows nothing of it draws the
/// plain repeat. It is an [`Option`] on the definition and skipped when absent,
/// which keeps every library written before it byte for byte the library it
/// was.
///
/// The lattice suits a surface without structure at the scale of a repeat:
/// plaster, concrete, render, stone, earth. A surface whose pattern has to line
/// up across the repeat, such as brick courses, tiles, planks or panel seams,
/// breaks where two cells meet, and wants [`AntiTiling::macro_only`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AntiTiling {
    /// Read the maps through the random lattice. Off, the maps are read
    /// plainly and only the macro variation applies.
    pub stochastic: bool,
    /// Also turn each cell's read by a random quarter turn, which hides the
    /// repeat better still but turns the surface's features with it. Off by
    /// default, because streaks that run down a wall do not run across it. A
    /// renderer ignores it where the repeat is not square, because a turned
    /// read of an oblong repeat is a stretched one.
    pub rotate: bool,
    /// Lattice cells along one repeat, in `1..=16`. Two by default: small
    /// enough that no feature comes round in the same company, large enough
    /// that the blend zones between cells do not read as a quilt.
    pub cells_per_repeat: f32,
    /// The wavelength of the macro variation in metres, positive. The noise
    /// has a second octave at a third of it.
    pub macro_metres: f32,
    /// How far the macro variation moves the albedo, in `0..=1`: a strength of
    /// a tenth darkens and lightens by up to a tenth. Zero turns it off. The
    /// roughness moves the other way by half as much, so the darker patches
    /// read as grime rather than as paint.
    pub macro_strength: f32,
}

impl Default for AntiTiling {
    fn default() -> Self {
        Self {
            stochastic: true,
            rotate: false,
            cells_per_repeat: 2.0,
            macro_metres: 24.0,
            macro_strength: 0.12,
        }
    }
}

impl AntiTiling {
    /// The macro variation alone, for a surface whose pattern has to line up
    /// across its repeat: brick, tile, planks, panels.
    pub fn macro_only() -> Self {
        Self {
            stochastic: false,
            ..Self::default()
        }
    }

    /// Check the ranges each field documents.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.cells_per_repeat.is_finite() && (1.0..=16.0).contains(&self.cells_per_repeat),
            &format!("{path}.cells_per_repeat"),
            "lattice cells per repeat must be finite in 1..=16",
        )?;
        require(
            self.macro_metres.is_finite() && self.macro_metres > 0.0,
            &format!("{path}.macro_metres"),
            "the macro variation's wavelength must be finite and positive",
        )?;
        require(
            self.macro_strength.is_finite() && (0.0..=1.0).contains(&self.macro_strength),
            &format!("{path}.macro_strength"),
            "the macro variation's strength must be finite in 0..=1",
        )
    }
}

/// Geometry-aware Substance-style procedural weathering and variation layered on
/// top of a surface's base PBR maps in the shader.
///
/// Reads the per-vertex signals baked into cooked `.ashlar` v2 meshes
/// (`local_ao`, `sky_visibility`, `signed_curvature`) together with world-space
/// breakup noise, the world-space normal (`N.y`), and the instance's base
/// height (`base_y`) and origin hash so a single shared material asset acquires
/// crisp edge wear, crevice grime, outdoor moss/dust, ground-contact damp, and
/// building-to-building colour variation at runtime with zero unique textures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SmartProfile {
    /// Convex edge and bevel abrasion in `0..=1`, modulated by 3D breakup noise.
    pub edge_wear: f32,
    /// Concave crevice and short-range ambient-occlusion grime in `0..=1`.
    pub cavity_grime: f32,
    /// Outdoor upward-facing moss, lichen or dust accumulation in `0..=1`,
    /// gated by `N.y > 0` and `sky_visibility` so indoor surfaces stay clean.
    pub moss: f32,
    /// Capillary damp and splash darkening in `0..=1` over a noise-warped band
    /// above the building's base height.
    pub rising_damp: f32,
    /// Subtle per-building albedo hue/value shift in `0..=1` hashed from the
    /// instance's world-space origin and seed.
    pub tint_variation: f32,
    /// Close-up sub-centimetre surface grain normal perturbation in `0..=1`,
    /// attenuated smoothly with camera distance to avoid distant specular aliasing.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub micro_detail: f32,
}

impl SmartProfile {
    /// Check that every weathering dial is finite in `0..=1`.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        for (field, value) in [
            ("edge_wear", self.edge_wear),
            ("cavity_grime", self.cavity_grime),
            ("moss", self.moss),
            ("rising_damp", self.rising_damp),
            ("tint_variation", self.tint_variation),
            ("micro_detail", self.micro_detail),
        ] {
            require(
                value.is_finite() && (0.0..=1.0).contains(&value),
                &format!("{path}.{field}"),
                &format!("{field} must be finite in 0..=1"),
            )?;
        }
        Ok(())
    }
}

/// Animated physical water optics, wave relief and shoreline foam rendered by
/// Ashlar's extended surface shader (`AshlarSurfaceMaterial`).
///
/// Evaluates multi-directional trochoidal ripples along [`Self::flow_direction`],
/// Beer-Lambert optical absorption from shallow [`MaterialDefinition::base_color`]
/// into [`Self::deep_color`] over [`Self::clarity`] metres, animated shallow
/// riverbed caustics, scrolling shoreline and obstacle foam, and physical
/// Schlick Fresnel sky reflections.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WaterProfile {
    /// Deep-water linear RGB volume scatter colour, each component in `0..=1`.
    pub deep_color: [f32; 3],
    /// Beer-Lambert optical extinction depth in metres (`> 0`).
    pub clarity: f32,
    /// Normal-perturbation wave steepness in `0..=1`.
    pub wave_amplitude: f32,
    /// Wave phase and foam scroll speed multiplier in `0..=8`.
    pub wave_speed: f32,
    /// World-space XZ flow vector (`[flow_x, flow_z]`), non-zero.
    pub flow_direction: [f32; 2],
    /// Shoreline, rapid and obstacle foam intensity in `0..=1`.
    pub foam_strength: f32,
    /// How much of the frame behind the water is seen through it, bent by
    /// its ripples and absorbed with depth, in `0..=1`. Zero, the default,
    /// blends the water over the frame as before and is not written. Above
    /// zero a renderer draws the water after the opaque scene and reads the
    /// scene's colour behind it, which the camera has to keep a copy of.
    #[serde(skip_serializing_if = "is_zero")]
    pub refraction: f32,
    /// The waves that lift the surface. Still by default, and then not
    /// written.
    #[serde(skip_serializing_if = "WaterWaves::is_still")]
    pub swell: WaterWaves,
}

/// One travelling wave of a [`WaterWaves`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaterWave {
    /// The way it travels, world `[x, z]`. Its length does not matter.
    pub direction: [f32; 2],
    /// Crest to crest, in metres (`> 0`).
    pub length: f32,
    /// Half the height from trough to crest in calm air, in metres (`>= 0`).
    pub amplitude: f32,
}

/// The waves on a body of water: a short sum of travelling waves.
///
/// It is one description for the renderer and for the game. A shader lifts
/// the surface and leans its normal by [`Self::terms`]; [`Self::height`] and
/// [`Self::normal`] answer the same surface on the CPU, at a point and a
/// time, so a thing floats on what is drawn with nothing read back.
///
/// The surface is `sum(amplitude * sin(k . xz - omega * t))`, each wave with
/// the deep-water speed of its length, `omega = sqrt(9.81 * |k|)`. A point
/// moves up and down only, so the height at `xz` is exact. The wind raises
/// every amplitude by [`Self::raise`].
///
/// A renderer may damp the waves toward a shore, where the CPU's answer is
/// then the larger. In open water the two agree.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WaterWaves {
    /// The waves. One with no amplitude is none.
    pub waves: [WaterWave; 4],
    /// How much the wind adds to every amplitude: the square of its strength
    /// in metres times this, as a multiple of the calm amplitude (`>= 0`).
    /// The wind strength is what sways the trees, `AshlarWind::strength` in
    /// `ashlar-bevy`. It is squared so a gale half as strong again as a
    /// breeze makes waves that are plainly bigger.
    pub wind_gain: f32,
}

impl Default for WaterWaves {
    fn default() -> Self {
        Self::still()
    }
}

/// Gravity, metres a second squared, for a wave's speed.
const GRAVITY: f32 = 9.81;

impl WaterWaves {
    /// No waves.
    #[must_use]
    pub const fn still() -> Self {
        let none = WaterWave {
            direction: [1.0, 0.0],
            length: 1.0,
            amplitude: 0.0,
        };
        Self {
            waves: [none; 4],
            wind_gain: 0.0,
        }
    }

    /// A pond's or a small lake's: four waves from 5.5 m down to 1.3 m long,
    /// 2 cm to 0.4 cm in calm air, fanned about `wind`, the way the wind
    /// blows. A wind of 0.17 m, the trees' usual breeze, makes them 2.7
    /// times that and a gale's 0.25 m 4.8 times.
    #[must_use]
    pub fn pond(wind: [f32; 2]) -> Self {
        let turn = wind[1].atan2(wind[0]);
        let wave = |by: f32, length: f32, amplitude: f32| WaterWave {
            direction: [(turn + by).cos(), (turn + by).sin()],
            length,
            amplitude,
        };
        Self {
            waves: [
                wave(0.10, 5.5, 0.020),
                wave(-0.42, 3.4, 0.013),
                wave(0.63, 2.1, 0.007),
                wave(-0.95, 1.3, 0.004),
            ],
            wind_gain: 60.0,
        }
    }

    /// Whether no wave has any amplitude.
    #[must_use]
    pub fn is_still(&self) -> bool {
        self.waves.iter().all(|wave| wave.amplitude <= 0.0)
    }

    /// What every amplitude is multiplied by in a wind of `wind_strength`
    /// metres.
    #[must_use]
    pub fn raise(&self, wind_strength: f32) -> f32 {
        let wind = wind_strength.max(0.0);
        1.0 + self.wind_gain * wind * wind
    }

    /// Each wave as a shader takes it: `[k_x, k_z, omega, amplitude]`, the
    /// wave vector in radians a metre, the angular speed in radians a
    /// second, and the calm amplitude in metres.
    #[must_use]
    pub fn terms(&self) -> [[f32; 4]; 4] {
        self.waves.map(|wave| {
            let [x, z] = wave.direction;
            let along = x.hypot(z);
            if wave.amplitude <= 0.0 || along <= 1e-6 || wave.length <= 1e-6 {
                return [0.0; 4];
            }
            let k = std::f32::consts::TAU / wave.length;
            [
                x / along * k,
                z / along * k,
                (GRAVITY * k).sqrt(),
                wave.amplitude,
            ]
        })
    }

    /// The surface's height over its level at world `xz`, `seconds` on the
    /// renderer's clock, in a wind of `wind_strength` metres.
    #[must_use]
    pub fn height(&self, xz: [f32; 2], seconds: f32, wind_strength: f32) -> f32 {
        let lift: f32 = self
            .terms()
            .iter()
            .map(|[kx, kz, omega, amplitude]| {
                amplitude * (kx * xz[0] + kz * xz[1] - omega * seconds).sin()
            })
            .sum();
        lift * self.raise(wind_strength)
    }

    /// The surface's unit normal at world `xz`, by the same sum.
    #[must_use]
    pub fn normal(&self, xz: [f32; 2], seconds: f32, wind_strength: f32) -> [f32; 3] {
        let (mut dx, mut dz) = (0.0_f32, 0.0_f32);
        for [kx, kz, omega, amplitude] in self.terms() {
            let slope = amplitude * (kx * xz[0] + kz * xz[1] - omega * seconds).cos();
            dx += slope * kx;
            dz += slope * kz;
        }
        let raise = self.raise(wind_strength);
        let (dx, dz) = (dx * raise, dz * raise);
        let length = (dx * dx + 1.0 + dz * dz).sqrt();
        [-dx / length, 1.0 / length, -dz / length]
    }

    /// Check the waves' lengths, amplitudes and the wind's gain.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        for (index, wave) in self.waves.iter().enumerate() {
            require(
                wave.direction.iter().all(|v| v.is_finite())
                    && wave.length.is_finite()
                    && wave.length > 0.0
                    && wave.amplitude.is_finite()
                    && (0.0..=2.0).contains(&wave.amplitude),
                &format!("{path}.waves[{index}]"),
                "a wave has a finite direction, a length > 0 and an amplitude in 0..=2 m",
            )?;
        }
        require(
            self.wind_gain.is_finite() && (0.0..=1000.0).contains(&self.wind_gain),
            &format!("{path}.wind_gain"),
            "wind_gain must be finite in 0..=1000",
        )
    }
}

impl Default for WaterProfile {
    fn default() -> Self {
        Self {
            deep_color: [0.012, 0.052, 0.068],
            clarity: 2.2,
            wave_amplitude: 0.38,
            wave_speed: 1.1,
            flow_direction: [0.8, 0.6],
            foam_strength: 0.68,
            refraction: 0.0,
            swell: WaterWaves::still(),
        }
    }
}

impl WaterProfile {
    /// How fast the water takes each colour out of light passing through it,
    /// linear RGB per metre: `exp(-absorption * metres)` is what is left.
    ///
    /// It follows from the two things the profile says. The colour that goes
    /// first is the one [`Self::deep_color`] has least of, so water with a
    /// green-blue depth takes red out within a metre and blue last. And
    /// [`Self::clarity`] sets the scale: at about twice its depth a pale bed
    /// is a twentieth as bright as at the shore.
    #[must_use]
    pub fn absorption(&self) -> [f32; 3] {
        let strongest = self
            .deep_color
            .iter()
            .fold(1e-4_f32, |most, channel| most.max(*channel));
        self.deep_color.map(|channel| {
            let share = (channel / strongest).clamp(0.02, 1.0);
            (0.14 - 0.5 * share.ln()) * 4.2 / self.clarity.max(0.05)
        })
    }

    /// What the depth of the water sends back of white light falling on it,
    /// linear RGB: the colour of water too deep to see the bed through.
    #[must_use]
    pub fn scatter(&self) -> [f32; 3] {
        self.deep_color.map(|channel| channel * 0.3)
    }

    /// Check optical absorption, wave parameters and flow vector.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.deep_color
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
            &format!("{path}.deep_color"),
            "deep_color channels must be finite in 0..=1",
        )?;
        require(
            self.clarity.is_finite() && self.clarity > 0.0,
            &format!("{path}.clarity"),
            "clarity extinction depth must be finite and positive",
        )?;
        require(
            self.wave_amplitude.is_finite() && (0.0..=1.0).contains(&self.wave_amplitude),
            &format!("{path}.wave_amplitude"),
            "wave_amplitude must be finite in 0..=1",
        )?;
        require(
            self.wave_speed.is_finite() && (0.0..=8.0).contains(&self.wave_speed),
            &format!("{path}.wave_speed"),
            "wave_speed must be finite in 0..=8",
        )?;
        require(
            self.flow_direction.iter().all(|v| v.is_finite())
                && self.flow_direction[0].hypot(self.flow_direction[1]) > 1e-4,
            &format!("{path}.flow_direction"),
            "flow_direction must be finite and non-zero",
        )?;
        require(
            self.foam_strength.is_finite() && (0.0..=1.0).contains(&self.foam_strength),
            &format!("{path}.foam_strength"),
            "foam_strength must be finite in 0..=1",
        )?;
        require(
            self.refraction.is_finite() && (0.0..=1.0).contains(&self.refraction),
            &format!("{path}.refraction"),
            "refraction must be finite in 0..=1",
        )?;
        self.swell.check(&format!("{path}.swell"))
    }
}

/// Parallax 3D ray-box interior mapping for closed or distant facade windows.
///
/// Traces a view ray behind each window fragment into a virtual grid of
/// `[width, height, depth]` metre rooms aligned to the building's origin and
/// base height, rendering recessed ceiling luminaires, warm/cool Kelvin room
/// variation, partial venetian blinds, mid-room silhouettes, corner ambient
/// occlusion, and Schlick Fresnel exterior glass reflections in two triangles.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InteriorMapping {
    /// Virtual room cell `[width, height, depth]` in metres, each positive.
    pub room_size: [f32; 3],
    /// Linear RGB radiance emitted by lit virtual ceiling fixtures (`>= 0`).
    pub emission: [f32; 3],
    /// Fraction of virtual rooms whose lights are switched on, in `0..=1`.
    pub night_lit_fraction: f32,
    /// Normal-incidence Schlick Fresnel exterior glass reflectance, in `0..=1`.
    pub glass_reflectance: f32,
    /// Share of virtual rooms with venetian blinds part drawn, in `0..=1`.
    /// The default suits offices; a house or a keep has none.
    pub blinds: f32,
}

impl Default for InteriorMapping {
    fn default() -> Self {
        Self {
            room_size: [3.6, 3.2, 4.2],
            emission: [2.8, 2.2, 1.5],
            night_lit_fraction: 0.45,
            glass_reflectance: 0.08,
            blinds: 0.58,
        }
    }
}

impl InteriorMapping {
    /// Check room dimensions, emission and fractions.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.room_size.iter().all(|v| v.is_finite() && *v > 0.0),
            &format!("{path}.room_size"),
            "virtual room dimensions must be finite and positive",
        )?;
        require(
            self.emission.iter().all(|v| v.is_finite() && *v >= 0.0),
            &format!("{path}.emission"),
            "interior emission must be finite and nonnegative",
        )?;
        require(
            self.night_lit_fraction.is_finite() && (0.0..=1.0).contains(&self.night_lit_fraction),
            &format!("{path}.night_lit_fraction"),
            "night_lit_fraction must be finite in 0..=1",
        )?;
        require(
            self.glass_reflectance.is_finite() && (0.0..=1.0).contains(&self.glass_reflectance),
            &format!("{path}.glass_reflectance"),
            "glass_reflectance must be finite in 0..=1",
        )?;
        require(
            self.blinds.is_finite() && (0.0..=1.0).contains(&self.blinds),
            &format!("{path}.blinds"),
            "blinds must be finite in 0..=1",
        )
    }
}

/// Which windows of a facade are lit, decided window by window in the shader
/// (`AshlarSurfaceMaterial`), so one baked facade serves every building of a
/// family and each building still lights its own offices.
///
/// The surface's texture repeat holds [`Self::cells`] windows, a bay across
/// and a storey up each. A fragment's window is the cell its UV falls in,
/// counted from the UV origin and not wrapped: column `floor(u * cells[0])`
/// and row `floor(v * cells[1])`, with `u` and `v` in texture repeats. Every
/// window of one row whose column is the same modulo [`Self::classes`] wears
/// one glazing, picked by a hash of the row and the class
/// ([`Self::glazing`]); a share of rows ([`Self::dark_rows`]) wears glazing 0
/// in every class. The surface's own emissive, its constant times its map, is
/// multiplied by that glazing's colour, so the emissive map says where a window
/// glows and how, and this says in what colour and whether at all.
///
/// A building gives itself a pattern of its own by where its UVs start: a
/// whole number of rows of offset is another set of storeys. A game that lights
/// the same building's nearer levels slot by slot asks [`Self::glazing`] for
/// each storey and class, and the two agree texel for texel because the shader
/// runs the same integer hash on the same thresholds.
///
/// A flat face shows every window whole from any angle, where a modelled one
/// hides a strip of glass behind each jamb, fin and blade. [`Self::depth`],
/// [`Self::fins`] and [`Self::blade`] say how deep the glass stands and how
/// far the fins and blades reach,
/// and the shader hides the strip they would: it reads the emissive map again
/// where the line of sight meets the glass, and a fragment whose glass that
/// is not keeps neither the light nor the glass's reflection.
///
/// The pattern, and the hiding, are the surface extension's
/// (`AshlarSurfaceMaterial`, which `AntiTilingPlugin` registers). A renderer
/// without it draws the surface's own emissive in every window, all of them
/// lit.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowLights {
    /// Windows a texture repeat holds, across and up, each in `1..=64`.
    pub cells: [u32; 2],
    /// How many classes a row's windows are dealt into by column, in `1..=16`.
    pub classes: u32,
    /// Each glazing's colour, linear RGB multiplied into the surface's emissive;
    /// every channel finite and nonnegative. Glazing 0 is the one a dark row
    /// wears.
    pub glazings: [[f32; 3]; 4],
    /// How often each glazing is picked in a row that is not dark, relative to
    /// the others; finite, nonnegative, not all zero.
    pub weights: [f32; 4],
    /// The share of rows that wear glazing 0 in every class, in `0..=1`.
    pub dark_rows: f32,
    /// The hash's seed, below `2^24` so the shader's uniform carries it exactly.
    pub seed: u32,
    /// How far the glass stands behind the surface, in metres, in `0..=4`:
    /// seen at an angle, its reveal hides a strip of each window this deep
    /// times the angle's tangent. Zero for glass on the face.
    pub depth: f32,
    /// Fins between the windows: how far each stands out of the face, and how
    /// far it stands from the edge of the opening beside it, in metres, each
    /// in `0..=4`. Seen steeply enough along the facade a fin hides more of
    /// the next window than the reveal does. `[0.0, 0.0]` for none.
    pub fins: [f32; 2],
    /// A blade down the middle of each window, how far it stands out of the
    /// face in metres, in `0..=4`; zero for none. Seen at an angle it hides a
    /// strip of glass beside it as deep as the reveal and the blade together,
    /// and the shader hides that much beside every edge of a window's glass,
    /// the blade's own included, so the emissive map leaves the blade dark.
    pub blade: f32,
}

impl Default for WindowLights {
    fn default() -> Self {
        Self {
            cells: [1, 1],
            classes: 3,
            glazings: [
                [0.0; 3],
                [0.16, 0.18, 0.24],
                [0.95, 0.52, 0.2],
                [0.42, 0.66, 1.0],
            ],
            weights: [0.5, 0.22, 0.16, 0.12],
            dark_rows: 0.3,
            seed: 0,
            depth: 0.0,
            fins: [0.0, 0.0],
            blade: 0.0,
        }
    }
}

impl WindowLights {
    /// The hash's resolution: draws are compared as integers in `0..ONE`,
    /// which a 32-bit float holds exactly.
    pub const ONE: u32 = 1 << 24;

    /// Check the grid, the glazings, the weights, the dark share and the seed.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.cells.iter().all(|c| (1..=64).contains(c)),
            &format!("{path}.cells"),
            "cells must be in 1..=64 each way",
        )?;
        require(
            (1..=16).contains(&self.classes),
            &format!("{path}.classes"),
            "classes must be in 1..=16",
        )?;
        require(
            self.glazings
                .iter()
                .flatten()
                .all(|c| c.is_finite() && *c >= 0.0),
            &format!("{path}.glazings"),
            "glazing colours must be finite and nonnegative",
        )?;
        require(
            self.weights.iter().all(|w| w.is_finite() && *w >= 0.0)
                && self.weights.iter().sum::<f32>() > 0.0,
            &format!("{path}.weights"),
            "weights must be finite, nonnegative and not all zero",
        )?;
        require(
            self.dark_rows.is_finite() && (0.0..=1.0).contains(&self.dark_rows),
            &format!("{path}.dark_rows"),
            "dark_rows must be finite in 0..=1",
        )?;
        require(
            self.seed < Self::ONE,
            &format!("{path}.seed"),
            "seed must be below 2^24",
        )?;
        require(
            [self.depth, self.blade]
                .into_iter()
                .chain(self.fins)
                .all(|metres| metres.is_finite() && (0.0..=4.0).contains(&metres)),
            &format!("{path}.depth"),
            "depth, fins and blade must be finite in 0..=4 metres",
        )
    }

    /// The thresholds the draws are compared with, in `0..=ONE`: the dark
    /// rows' share, then the running sum of the weights after glazings 0, 1
    /// and 2. A draw below the first makes a row dark; a draw at or above the
    /// `k`th running sum picks a glazing past `k`. What the shader's uniform
    /// carries, so both sides compare the same integers.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "shares in 0..=1 scaled to 2^24, which f64 and u32 both hold exactly"
    )]
    pub fn thresholds(&self) -> [u32; 4] {
        let one = f64::from(Self::ONE);
        let total: f64 = self.weights.iter().map(|w| f64::from(*w)).sum();
        let mut running = 0.0;
        let mut cuts = [0; 4];
        cuts[0] = (f64::from(self.dark_rows.clamp(0.0, 1.0)) * one).round() as u32;
        for (cut, weight) in cuts[1..].iter_mut().zip(self.weights) {
            running += f64::from(weight);
            *cut = ((running / total) * one).round().min(one) as u32;
        }
        cuts
    }

    /// The glazing, `0..4`, the window in `row` and `column` wears.
    #[must_use]
    pub fn glazing(&self, row: i32, column: i32) -> usize {
        let cuts = self.thresholds();
        if window_draw(row, 0, self.seed, 1) < cuts[0] {
            return 0;
        }
        let class = column
            .rem_euclid(self.classes.max(1).cast_signed())
            .cast_unsigned();
        let draw = window_draw(row, class, self.seed, 2);
        cuts[1..].iter().filter(|cut| draw >= **cut).count()
    }

    /// Whether every window of `row` is dark because the row is.
    #[must_use]
    pub fn dark_row(&self, row: i32) -> bool {
        window_draw(row, 0, self.seed, 1) < self.thresholds()[0]
    }
}

/// One avalanche of a 32-bit integer (Wellons' `lowbias32`), the step both the
/// window hash here and its copy in the shader are built from.
const fn window_mix(x: u32) -> u32 {
    let mut h = x;
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    h
}

/// A draw in `0..WindowLights::ONE` for a row, a class, a seed and a stream.
/// Integer arithmetic only, so the shader's copy gives the same bits.
const fn window_draw(row: i32, class: u32, seed: u32, stream: u32) -> u32 {
    let salt = window_mix(seed ^ stream.wrapping_mul(0x9e37_79b9));
    window_mix(row.cast_unsigned() ^ window_mix(class ^ salt)) >> 8
}

/// Four-layer height-modulated terrain splat palette (`[turf, rock, scree, road]`).
///
/// When present on a [`MaterialDefinition`], continuous welded terrain meshes
/// carrying the per-vertex `"ashlar:splat"` weight stream blend all four
/// referenced [`MaterialLibrary`] entries per pixel using height-modulated
/// weights (`height + weight`) rather than discrete per-triangle material
/// buckets, eliminating sawtooth road, riverbank and cliff seams.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TerrainSplat {
    /// Material keys in the enclosing [`MaterialLibrary`] for the four splat
    /// channels: `[0]` primary ground (turf/snow/sand), `[1]` steep cliff/rock,
    /// `[2]` talus/scree/riverbed, and `[3]` path/cobblestone road.
    pub layers: [String; 4],
    /// Sharpness of the height-modulated blend in `0..=1` (`0` = linear cross-fade,
    /// `1` = crisp cobblestone-and-crevice emergence).
    pub height_sharpness: f32,
    /// Project layer `[1]` (`rock`) with steep-slope triplanar coordinates where
    /// the surface normal tilts away from `+Y`, eliminating vertical UV stretching
    /// on continuous welded cliff faces.
    pub triplanar_rock: bool,
}

impl Default for TerrainSplat {
    fn default() -> Self {
        Self {
            layers: std::array::from_fn(|_| String::new()),
            height_sharpness: 0.78,
            triplanar_rock: true,
        }
    }
}

impl TerrainSplat {
    /// Check layer material keys and height-modulation sharpness.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        for (index, layer) in self.layers.iter().enumerate() {
            name(layer, &format!("{path}.layers[{index}]"))?;
        }
        require(
            self.height_sharpness.is_finite() && (0.0..=1.0).contains(&self.height_sharpness),
            &format!("{path}.height_sharpness"),
            "height_sharpness must be finite in 0..=1",
        )
    }
}

/// Wrap scatter, which stands in for subsurface scattering
/// (`AshlarSurfaceMaterial`).
///
/// Part of each directional light's diffuse is moved from the lit side past
/// the terminator and none is added. Not light transport. Shut out where the
/// baked sky visibility is low. Not drawn on a definition with
/// `diffuse_transmission`, whose scatter is the light Bevy passes through the
/// sheet.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SubsurfaceProfile {
    /// Tint of the light moved past the terminator, each channel in `0..=2`.
    /// Scaled down so no channel is above one.
    pub color: [f32; 3],
    /// How much of the diffuse term follows the wrapped cosine instead of
    /// Lambert's, in `0..=1`.
    pub strength: f32,
    /// How far the light wraps past the terminator, in `0..=1`.
    pub distortion: f32,
    /// Not read. Still checked to be in `1..=16`.
    pub power: f32,
}

impl Default for SubsurfaceProfile {
    fn default() -> Self {
        Self {
            color: [0.88, 1.08, 0.36],
            strength: 0.45,
            distortion: 0.38,
            power: 4.0,
        }
    }
}

impl SubsurfaceProfile {
    /// Check colour spectrum, scatter strength, normal distortion and phase exponent.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.color
                .iter()
                .all(|v| v.is_finite() && (0.0..=2.0).contains(v)),
            &format!("{path}.color"),
            "subsurface color channels must be finite in 0..=2",
        )?;
        require(
            self.strength.is_finite() && (0.0..=1.0).contains(&self.strength),
            &format!("{path}.strength"),
            "subsurface strength must be finite in 0..=1",
        )?;
        require(
            self.distortion.is_finite() && (0.0..=1.0).contains(&self.distortion),
            &format!("{path}.distortion"),
            "subsurface distortion must be finite in 0..=1",
        )?;
        require(
            self.power.is_finite() && (1.0..=16.0).contains(&self.power),
            &format!("{path}.power"),
            "subsurface power must be finite in 1..=16",
        )
    }
}

/// Secondary dielectric clearcoat lacquer or ceramic glaze lobe (`IOR = 1.5`,
/// `F0 = 0.04`) evaluated over the smooth macro surface normal (`AshlarSurfaceMaterial`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClearcoatProfile {
    /// Clearcoat layer strength in `0..=1` (`0` = disabled, `1` = full lacquer/glaze coat).
    pub strength: f32,
    /// Perceptual roughness of the outer clearcoat/glaze layer in `0.03..=1`.
    pub roughness: f32,
}

impl Default for ClearcoatProfile {
    fn default() -> Self {
        Self {
            strength: 0.85,
            roughness: 0.08,
        }
    }
}

impl ClearcoatProfile {
    /// Check clearcoat strength and outer roughness bounds.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.strength.is_finite() && (0.0..=1.0).contains(&self.strength),
            &format!("{path}.strength"),
            "clearcoat strength must be finite in 0..=1",
        )?;
        require(
            self.roughness.is_finite() && (0.03..=1.0).contains(&self.roughness),
            &format!("{path}.roughness"),
            "clearcoat roughness must be finite in 0.03..=1",
        )
    }
}

/// Tangent-aligned anisotropic GGX specular profile for brushed steel, lathe-turned
/// metals, fullered blades and combed satin (`AshlarSurfaceMaterial`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnisotropyProfile {
    /// Anisotropic highlight stretch in `-1..=1` (`> 0` stretches along the rotated
    /// tangent, `< 0` along the rotated bitangent).
    pub strength: f32,
    /// Tangent-plane brush angle in radians (`-TAU..=TAU`, `0` = `+U` tangent).
    pub rotation: f32,
}

impl Default for AnisotropyProfile {
    fn default() -> Self {
        Self {
            strength: 0.75,
            rotation: 0.0,
        }
    }
}

impl AnisotropyProfile {
    /// Check anisotropy strength and tangent rotation angle.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        let limit = std::f32::consts::TAU;
        require(
            self.strength.is_finite() && (-1.0..=1.0).contains(&self.strength),
            &format!("{path}.strength"),
            "anisotropy strength must be finite in -1..=1",
        )?;
        require(
            self.rotation.is_finite() && (-limit..=limit).contains(&self.rotation),
            &format!("{path}.rotation"),
            "anisotropy rotation must be finite in -TAU..=TAU",
        )
    }
}

/// Retroreflective grazing microfibre cloth sheen lobe (Charlie distribution) for
/// woven banners, velvet, brocade, wool and felt (`AshlarSurfaceMaterial`).
///
/// Drawn for directional, point and spot lights and the environment; what is
/// under it is dimmed by the sheen's albedo.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SheenProfile {
    /// Linear RGB grazing microfibre sheen tint, each channel in `0..=2`,
    /// clamped to one.
    pub color: [f32; 3],
    /// Microfibre sheen roughness in `0.05..=1` (`0.2` = tight satin rim,
    /// `0.6` = soft wool/velvet), drawn at no less than 0.2.
    pub roughness: f32,
}

impl Default for SheenProfile {
    fn default() -> Self {
        Self {
            color: [0.65, 0.58, 0.48],
            roughness: 0.45,
        }
    }
}

impl SheenProfile {
    /// Check sheen tint spectrum and microfibre roughness.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.color
                .iter()
                .all(|v| v.is_finite() && (0.0..=2.0).contains(v)),
            &format!("{path}.color"),
            "sheen color channels must be finite in 0..=2",
        )?;
        require(
            self.roughness.is_finite() && (0.05..=1.0).contains(&self.roughness),
            &format!("{path}.roughness"),
            "sheen roughness must be finite in 0.05..=1",
        )
    }
}

/// Stained glass through Bevy's specular transmission (`AshlarSurfaceMaterial`):
/// the pane shows what is behind it, refracted and tinted. Lead cames, metal in
/// the graph, stay solid. Give the camera `Hdr`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StainedGlassProfile {
    /// Optical transmission fraction on dielectric glass panes in `0..=1`.
    pub transmission: f32,
    /// Relative Beer-Lambert optical glass thickness in `0.05..=4`.
    pub thickness: f32,
    /// Refractive index in `1..=2.5` (`1.52` = crown cathedral glass).
    pub ior: f32,
    /// Haze, in `0..=4`: `glow / (1 + glow)` of the transmitted light is
    /// scattered in the glass and lit from behind by every light.
    pub glow: f32,
}

impl Default for StainedGlassProfile {
    fn default() -> Self {
        Self {
            transmission: 0.82,
            thickness: 0.65,
            ior: 1.52,
            glow: 1.35,
        }
    }
}

impl StainedGlassProfile {
    /// Check stained-glass transmission, Beer-Lambert thickness, IOR and glow bounds.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.transmission.is_finite() && (0.0..=1.0).contains(&self.transmission),
            &format!("{path}.transmission"),
            "stained_glass transmission must be finite in 0..=1",
        )?;
        require(
            self.thickness.is_finite() && (0.05..=4.0).contains(&self.thickness),
            &format!("{path}.thickness"),
            "stained_glass thickness must be finite in 0.05..=4",
        )?;
        require(
            self.ior.is_finite() && (1.0..=2.5).contains(&self.ior),
            &format!("{path}.ior"),
            "stained_glass ior must be finite in 1..=2.5",
        )?;
        require(
            self.glow.is_finite() && (0.0..=4.0).contains(&self.glow),
            &format!("{path}.glow"),
            "stained_glass glow must be finite in 0..=4",
        )
    }
}

/// A window pane you can see through, drawn blended over what is behind it
/// (`AshlarSurfaceMaterial`, premultiplied alpha): its own lit colour covers
/// `opacity` of the view, its reflection is added on top whatever the
/// opacity, and it casts no shadow. The one surface ashlar draws blended (ADR
/// 0012); a cut-out still uses [`Alpha::Mask`].
///
/// It needs no `Hdr` and copies nothing of the frame, which is what sets it
/// apart from [`StainedGlassProfile`]: there is no refraction, and a pane seen
/// through another pane may come out in the wrong order by a percent or two.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GlazingProfile {
    /// Linear RGB the pane passes, each in `0..=1`; multiplies the base colour
    /// map.
    pub tint: [f32; 3],
    /// Share of the view behind that the pane's own lit colour covers, above
    /// 0 and at most 0.6. The shader takes a zero opacity as no glazing, so a
    /// pane of 0 would draw opaque; the least clear pane is a small positive
    /// value.
    pub opacity: f32,
    /// Fresnel reflectance at normal incidence (F0), in `0..=0.2`; 0.04 is
    /// glass.
    pub reflectance: f32,
    /// Linear radiance added to the pane past `glow_from`, faded in over 20 m;
    /// what a lit room behind it gives off seen from that far. Finite, `>= 0`.
    pub glow: [f32; 3],
    /// Metres from the camera where the glow starts, in `0..=1000`.
    pub glow_from: f32,
}

impl Default for GlazingProfile {
    fn default() -> Self {
        Self {
            tint: [0.88, 0.93, 0.91],
            opacity: 0.12,
            reflectance: 0.04,
            glow: [0.0; 3],
            glow_from: 40.0,
        }
    }
}

impl GlazingProfile {
    /// Check the ranges the fields give, each at its own path: `{path}.tint`,
    /// `{path}.opacity`, `{path}.reflectance`, `{path}.glow` and
    /// `{path}.glow_from`.
    ///
    /// # Errors
    ///
    /// The first field outside its range.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.tint
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
            &format!("{path}.tint"),
            "glazing tint must be finite in 0..=1",
        )?;
        require(
            self.opacity.is_finite() && self.opacity > 0.0 && self.opacity <= 0.6,
            &format!("{path}.opacity"),
            "glazing opacity must be finite, above 0 and at most 0.6; the shader reads 0 as \
             no glazing and draws the pane opaque, and a pane that hides more of the room \
             behind it than 0.6 is a wall",
        )?;
        require(
            self.reflectance.is_finite() && (0.0..=0.2).contains(&self.reflectance),
            &format!("{path}.reflectance"),
            "glazing reflectance is F0 and must be finite in 0..=0.2; glass is 0.04",
        )?;
        require(
            self.glow.iter().all(|v| v.is_finite() && *v >= 0.0),
            &format!("{path}.glow"),
            "glazing glow must be finite and nonnegative",
        )?;
        require(
            self.glow_from.is_finite() && (0.0..=1000.0).contains(&self.glow_from),
            &format!("{path}.glow_from"),
            "glazing glow_from must be finite in 0..=1000 metres",
        )
    }
}

/// Whether a float is the default zero by its bits, so that a definition
/// written before a field existed serialises without it and `-0.0`, which is
/// a value somebody wrote, still round-trips as itself.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if hands the field by reference"
)]
fn is_zero(value: &f32) -> bool {
    value.to_bits() == 0
}

/// Whether a switch is off, for the same reason as [`is_zero`].
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if hands the field by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// PBR surface definition. Paths are content keys resolved by an IO adapter.
/// Linear data maps use OpenGL normals and packed R=occlusion/G=roughness/B=metallic.
///
/// Opaque and one-sided unless [`Self::alpha`], [`Self::double_sided`] and
/// [`Self::diffuse_transmission`] say otherwise, which is what a leaf card or
/// a curtain needs and a wall never does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaterialDefinition {
    /// sRGB color multiplier; opaque RGB only in this initial material contract.
    pub base_color: [f32; 3],
    /// Perceptual roughness multiplier, from zero to one.
    pub roughness: f32,
    /// Metallic multiplier, from zero to one.
    pub metallic: f32,
    /// Linear emitted RGB, allowed to exceed one.
    pub emissive: [f32; 3],
    /// Physical size of one texture repeat along the two projected UV axes.
    pub tile_metres: [f32; 2],
    /// This definition lays its graph at this many times the repeat the graph
    /// was drawn for, on purpose.
    ///
    /// Advisory, like `tile_metres` itself: nothing here changes what a
    /// backend rasterises or binds, only what a tiling check is quiet about.
    /// A specimen sheet or a benchmark scales a whole material down to fake
    /// distance, and a storey that would not otherwise divide evenly into a
    /// material's declared repeat is sized to a whole number of repeats
    /// instead — both lay the graph's own repeat at `tile_scale` times itself
    /// on purpose, and this is how a definition says the disagreement between
    /// `tile_metres` and the graph's declared one is deliberate rather than a
    /// typo. Skipped when absent, which is what keeps a library written
    /// before this field existed byte for byte the library it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_scale: Option<f32>,
    /// Pattern offset in texture repeats, useful for instance-bound finish variants.
    pub uv_offset: [f32; 2],
    /// Where the varying detail comes from, if there is any.
    pub surface: Surface,
    /// Geometry grown out of the same graph, where the surface names one.
    ///
    /// Skipped when absent, which is what keeps every library written before
    /// strands existed byte for byte the library it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strands: Option<StrandSettings>,
    /// Whether the base colour's alpha cuts the surface out.
    ///
    /// The alpha is the base colour map's, which a graph writes from
    /// `PbrOutput::opacity` and a painted file carries itself. Skipped when
    /// opaque, which keeps every library written before cut-outs byte for byte
    /// the library it was.
    #[serde(default, skip_serializing_if = "Alpha::is_opaque")]
    pub alpha: Alpha,
    /// Whether both faces are drawn and lit, with back-face culling off.
    ///
    /// A leaf card or a hanging cloth is one sheet seen from either side; a
    /// wall is a closed solid whose back faces are inside it, and culling them
    /// is half its fill. Skipped when off.
    #[serde(default, skip_serializing_if = "is_false")]
    pub double_sided: bool,
    /// The share of diffuse light that passes through the surface, in `0..=1`.
    ///
    /// What makes a leaf glow when the sun is behind it. Zero is an ordinary
    /// opaque surface and costs nothing; anything above it asks the renderer
    /// for its transmitted-light path. Skipped when zero.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub diffuse_transmission: f32,
    /// Physical relief depth in metres (`0..=0.08`, `0` = disabled) for close-up
    /// raymarched Parallax Occlusion Mapping when [`Self::surface`] provides a
    /// height map.
    ///
    /// Attenuated smoothly with camera distance so street-level and first-person
    /// views gain genuine recessed mortar joints, cobblestones and roof-tile laps
    /// at zero geometry cost while mid- and far-field views pay nothing. Skipped
    /// when zero.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub parallax_depth: f32,
    /// Whether a renderer reads the maps so their repeat does not show; see
    /// [`AntiTiling`]. Skipped when absent, which keeps every library written
    /// before it byte for byte the library it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anti_tiling: Option<AntiTiling>,
    /// Optional geometry-aware procedural weathering and per-building tint
    /// variation; see [`SmartProfile`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smart: Option<SmartProfile>,
    /// Optional 3D parallax virtual rooms behind facade glass; see
    /// [`InteriorMapping`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interior_mapping: Option<InteriorMapping>,
    /// Optional window-by-window lit pattern over the surface's emissive; see
    /// [`WindowLights`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_lights: Option<WindowLights>,
    /// Optional animated physical water surface profile; see [`WaterProfile`].
    /// Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<WaterProfile>,
    /// Optional 4-layer height-modulated terrain splat palette (`[turf, rock, scree, road]`);
    /// see [`TerrainSplat`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain_splat: Option<TerrainSplat>,
    /// Optional wrap scatter, which stands in for subsurface scattering; see
    /// [`SubsurfaceProfile`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subsurface: Option<SubsurfaceProfile>,
    /// Optional explicit strength in `0..=2` for horizon specular/normal
    /// self-occlusion on deeply sculpted surfaces (`None` uses the renderer's
    /// physical default whenever a normal map, POM or splat is active).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon_occlusion: Option<f32>,
    /// Optional secondary dielectric clearcoat lacquer or ceramic glaze lobe;
    /// see [`ClearcoatProfile`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearcoat: Option<ClearcoatProfile>,
    /// Optional tangent-aligned anisotropic GGX specular profile; see
    /// [`AnisotropyProfile`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anisotropy: Option<AnisotropyProfile>,
    /// Optional retroreflective grazing microfibre cloth sheen lobe; see
    /// [`SheenProfile`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheen: Option<SheenProfile>,
    /// Optional stained glass through Bevy's specular transmission; see
    /// [`StainedGlassProfile`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stained_glass: Option<StainedGlassProfile>,
    /// Optional see-through window pane, drawn blended; see
    /// [`GlazingProfile`]. Skipped when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glazing: Option<GlazingProfile>,
}

impl Default for MaterialDefinition {
    fn default() -> Self {
        Self {
            base_color: [1.0; 3],
            roughness: 0.8,
            metallic: 0.0,
            emissive: [0.0; 3],
            tile_metres: [1.0; 2],
            tile_scale: None,
            uv_offset: [0.0; 2],
            surface: Surface::Plain,
            strands: None,
            alpha: Alpha::Opaque,
            double_sided: false,
            diffuse_transmission: 0.0,
            parallax_depth: 0.0,
            anti_tiling: None,
            smart: None,
            interior_mapping: None,
            window_lights: None,
            water: None,
            terrain_splat: None,
            subsurface: None,
            horizon_occlusion: None,
            clearcoat: None,
            anisotropy: None,
            sheen: None,
            stained_glass: None,
            glazing: None,
        }
    }
}

impl MaterialDefinition {
    /// Check numeric ranges and resource identities before creating GPU assets.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.uv_offset.iter().all(|v| v.is_finite()),
            path,
            "UV offset must be finite",
        )?;
        require(
            self.base_color
                .iter()
                .chain([&self.roughness, &self.metallic])
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
            path,
            "color, roughness and metallic must be finite in 0..=1",
        )?;
        require(
            self.emissive.iter().all(|v| v.is_finite() && *v >= 0.0),
            path,
            "emissive must be finite and nonnegative",
        )?;
        require(
            self.tile_metres
                .iter()
                .all(|v| v.is_finite() && *v > 0.0 && v.recip().is_finite()),
            path,
            "texture repeat size must be finite and positive with a finite reciprocal",
        )?;
        require(
            self.tile_scale.is_none_or(|v| v.is_finite() && v > 0.0),
            path,
            "declared tile scale must be finite and positive",
        )?;
        if let Alpha::Mask { cutoff } = self.alpha {
            require(
                cutoff.is_finite() && cutoff > 0.0 && cutoff < 1.0,
                &format!("{path}.alpha.cutoff"),
                "an alpha cutoff must be finite and strictly between 0 and 1; at 0 nothing is \
                 cut and at 1 everything short of full alpha is",
            )?;
        }
        require(
            self.diffuse_transmission.is_finite()
                && (0.0..=1.0).contains(&self.diffuse_transmission),
            &format!("{path}.diffuse_transmission"),
            "diffuse transmission is a share of the diffuse light and must be finite in 0..=1",
        )?;
        require(
            self.parallax_depth.is_finite() && (0.0..=0.08).contains(&self.parallax_depth),
            &format!("{path}.parallax_depth"),
            "parallax_depth must be finite in 0..=0.08 metres",
        )?;
        self.surface.check(&format!("{path}.surface"))?;
        self.check_profiles(path)?;
        let Some(strands) = &self.strands else {
            return Ok(());
        };
        // A strand layer has to come from *somewhere*, and since 2026-09-20
        // there are two somewheres. A graph the surface names is the tool's:
        // `Graph` and `Shader` name one outright and `Files` names one
        // through its `baked_from`, and a scatter reads the layer out of it. A
        // `baked_set` is the game's: the layers are already grown and are in a
        // file, and the surface may then be anything at all — a lawn over
        // painted textures, or over nothing but constants.
        require(
            self.surface.graph().is_some() || strands.baked_set.is_some(),
            &format!("{path}.strands"),
            &format!(
                "this material has a {} surface, which names no material graph, and its strand \
                 settings name no `baked_set`; a strand layer is either scattered from a graph \
                 or read from a file, so give it a Graph or Shader surface, a Files surface \
                 that records the bake it came from, or the baked set it grows from",
                self.surface.label()
            ),
        )?;
        strands.check(&format!("{path}.strands"))
    }

    fn check_profiles(&self, path: &str) -> Result<(), ValidationError> {
        // First, so a pane that also asks for a profile it cannot be drawn
        // with is told so, whatever else is wrong with that profile.
        if let Some(glazing) = &self.glazing {
            self.check_glazing(glazing, &format!("{path}.glazing"))?;
        }
        if let Some(anti_tiling) = &self.anti_tiling {
            anti_tiling.check(&format!("{path}.anti_tiling"))?;
        }
        if let Some(smart) = &self.smart {
            smart.check(&format!("{path}.smart"))?;
        }
        if let Some(interior) = &self.interior_mapping {
            interior.check(&format!("{path}.interior_mapping"))?;
        }
        if let Some(lights) = &self.window_lights {
            lights.check(&format!("{path}.window_lights"))?;
        }
        if let Some(water) = &self.water {
            water.check(&format!("{path}.water"))?;
        }
        if let Some(splat) = &self.terrain_splat {
            splat.check(&format!("{path}.terrain_splat"))?;
        }
        if let Some(subsurface) = &self.subsurface {
            subsurface.check(&format!("{path}.subsurface"))?;
        }
        if let Some(horizon) = self.horizon_occlusion {
            require(
                horizon.is_finite() && (0.0..=2.0).contains(&horizon),
                &format!("{path}.horizon_occlusion"),
                "horizon_occlusion must be finite in 0..=2",
            )?;
        }
        if let Some(clearcoat) = &self.clearcoat {
            clearcoat.check(&format!("{path}.clearcoat"))?;
        }
        if let Some(anisotropy) = &self.anisotropy {
            anisotropy.check(&format!("{path}.anisotropy"))?;
        }
        if let Some(sheen) = &self.sheen {
            sheen.check(&format!("{path}.sheen"))?;
        }
        if let Some(stained_glass) = &self.stained_glass {
            stained_glass.check(&format!("{path}.stained_glass"))?;
        }
        Ok(())
    }

    /// A blended pane is drawn by one branch of the surface shader, which
    /// can be none of the others: each of these either needs the depth the
    /// pane does not write, or paints over the colour the pane lets through.
    fn check_glazing(&self, glazing: &GlazingProfile, path: &str) -> Result<(), ValidationError> {
        glazing.check(path)?;
        let clash = [
            (self.stained_glass.is_some(), "stained_glass"),
            (self.water.is_some(), "water"),
            (self.interior_mapping.is_some(), "interior_mapping"),
            (self.window_lights.is_some(), "window_lights"),
            (self.terrain_splat.is_some(), "terrain_splat"),
            (self.strands.is_some(), "strands"),
            (self.diffuse_transmission > 0.0, "diffuse_transmission"),
            (matches!(self.alpha, Alpha::Mask { .. }), "a mask alpha"),
        ]
        .into_iter()
        .find_map(|(set, name)| set.then_some(name));
        match clash {
            Some(name) => Err(ValidationError {
                path: path.to_owned(),
                reason: format!(
                    "a glazed pane is drawn blended and cannot also have {name}; a definition \
                     is one or the other"
                ),
            }),
            None => Ok(()),
        }
    }

    /// Whether this definition asks for Ashlar's extended surface shader
    /// ([`AntiTiling`], [`SmartProfile`], [`InteriorMapping`], [`WindowLights`],
    /// [`WaterProfile`], [`TerrainSplat`], [`SubsurfaceProfile`],
    /// [`ClearcoatProfile`], [`AnisotropyProfile`], [`SheenProfile`],
    /// [`StainedGlassProfile`], [`GlazingProfile`], [`Self::horizon_occlusion`]
    /// or [`Self::parallax_depth`]).
    #[must_use]
    pub fn uses_surface_extension(&self) -> bool {
        self.glazing.is_some()
            || self.anti_tiling.is_some()
            || self.smart.is_some()
            || self.interior_mapping.is_some()
            || self.window_lights.is_some()
            || self.water.is_some()
            || self.terrain_splat.is_some()
            || self.subsurface.is_some()
            || self.clearcoat.is_some()
            || self.anisotropy.is_some()
            || self.sheen.is_some()
            || self.stained_glass.is_some()
            || self.horizon_occlusion.is_some()
            || self.parallax_depth > 0.0
    }

    /// Resource keys for preflight loading; no filesystem assumptions in the domain.
    pub fn texture_keys(&self) -> impl Iterator<Item = &str> {
        self.surface.texture_keys()
    }

    /// The baked strand set this definition grows from, where it names one.
    ///
    /// Beside [`Self::texture_keys`] rather than in it: both are keys an
    /// adapter resolves and opens before a window exists, and they are not the
    /// same kind of file — a map is a texture container and this is a list of
    /// blades — so an adapter that opened one as the other would report the
    /// wrong thing about it.
    pub fn strand_set_key(&self) -> Option<&str> {
        self.strands.as_ref()?.baked_set.as_deref()
    }

    /// This definition as a [`Binding`] dresses it.
    ///
    /// Itself where the binding overrides nothing, which is nearly every slot
    /// in nearly every recipe, and a copy with the overrides written into its
    /// surface otherwise — so a caller applies a binding once and then deals in
    /// a definition, with nothing below it knowing an override happened.
    /// `None` where the binding overrides parameters of a surface that binds
    /// none; [`MaterialLibrary::check_for`] has already refused that by path,
    /// so a caller past validation can treat it as unreachable.
    pub fn overridden<'a>(&'a self, binding: &Binding) -> Option<Cow<'a, Self>> {
        if binding.params.is_empty() {
            return Some(Cow::Borrowed(self));
        }
        Some(Cow::Owned(Self {
            surface: self.surface.with_params(&binding.params)?,
            ..self.clone()
        }))
    }
}

/// What a [`MaterialLibrary`] is checked against: every slot something binds.
///
/// A building lives in a crate above this one, so the library asks for the one
/// thing it needs of it rather than for the building. `ashlar::Building`
/// implements this, which is what keeps `library.check_for(&building)` the
/// call it always was.
pub trait BoundSlots {
    /// Every binding in use, each with the path an error about it is reported
    /// at, such as `instances[tower].materials[stone]`.
    fn bound_slots(&self) -> impl Iterator<Item = (String, &Binding)>;
}

/// Independently authored material library, allowing styles to share recipes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialLibrary {
    /// Content key to surface definition. Recipe slots bind these keys.
    pub materials: BTreeMap<String, MaterialDefinition>,
}

impl MaterialLibrary {
    /// Validate definitions and all material keys used by a building, including cuts.
    ///
    /// A binding that overrides graph parameters is checked twice over: the
    /// definition it names has to exist, as every binding's does, and its
    /// surface has to be one that binds parameters at all — a
    /// [`Surface::Graph`] or a [`Surface::Shader`]. What this cannot check is
    /// whether the names it sets are parameters the *graph* declares, because a
    /// graph lives in a crate beside this one; the adapter that reads both
    /// libraries checks that, by the same path.
    pub fn check_for(&self, building: &impl BoundSlots) -> Result<(), ValidationError> {
        for (id, material) in &self.materials {
            name(id, "materials")?;
            material.check(&format!("materials[{id}]"))?;
            if let Some(splat) = &material.terrain_splat {
                for (index, layer) in splat.layers.iter().enumerate() {
                    let layer_path = format!("materials[{id}].terrain_splat.layers[{index}]");
                    let Some(target) = self.materials.get(layer) else {
                        return Err(ValidationError {
                            path: layer_path,
                            reason: format!("missing splat layer material definition {layer:?}"),
                        });
                    };
                    require(
                        target.terrain_splat.is_none(),
                        &layer_path,
                        "a terrain_splat layer must not itself declare terrain_splat",
                    )?;
                }
            }
        }
        for (path, binding) in building.bound_slots() {
            let Some(definition) = self.materials.get(&binding.material) else {
                return Err(ValidationError {
                    path,
                    reason: format!("missing material definition {:?}", binding.material),
                });
            };
            require(
                binding.params.is_empty() || definition.surface.params().is_some(),
                &path,
                &format!(
                    "material {:?} has a {} surface, which binds no graph parameters; an \
                     instance may override the parameters of a Graph or Shader surface only",
                    binding.material,
                    definition.surface.label()
                ),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The waves' normal is the slope of their height, a wind raises both,
    /// each wave travels its own way at its deep-water speed, and still
    /// water is level and is not written.
    #[test]
    fn the_waves_answer_one_surface_for_height_and_normal() {
        let waves = WaterWaves::pond([1.0, 0.35]);
        assert!(!waves.is_still() && WaterWaves::still().is_still());
        for (at, seconds, wind) in [
            ([0.0_f32, 0.0], 0.0_f32, 0.0_f32),
            ([3.7, -12.2], 4.25, 0.17),
            ([184.0, 118.0], 61.5, 0.5),
        ] {
            let h = |x: f32, z: f32| f64::from(waves.height([x, z], seconds, wind));
            let step = 0.01_f32;
            let dx = (h(at[0] + step, at[1]) - h(at[0] - step, at[1])) / 0.02;
            let dz = (h(at[0], at[1] + step) - h(at[0], at[1] - step)) / 0.02;
            let length = (dx * dx + 1.0 + dz * dz).sqrt();
            let normal = waves.normal(at, seconds, wind).map(f64::from);
            assert!((normal[0] + dx / length).abs() < 2e-3, "{normal:?} {dx}");
            assert!((normal[1] - 1.0 / length).abs() < 2e-3);
            assert!((normal[2] + dz / length).abs() < 2e-3, "{normal:?} {dz}");
            // The wind multiplies the height and nothing else.
            let calm = waves.height(at, seconds, 0.0);
            assert!((waves.height(at, seconds, wind) - calm * waves.raise(wind)).abs() < 1e-6);
        }
        assert!((waves.raise(0.25) - 4.75).abs() < 1e-5);
        assert!(waves.raise(0.25) > 1.7 * waves.raise(0.168));
        // The first wave: 5.5 m long, so it travels `sqrt(g * 5.5 / tau)` m/s.
        let [kx, kz, omega, amplitude] = waves.terms()[0];
        let k = kx.hypot(kz);
        assert!((k - std::f32::consts::TAU / 5.5).abs() < 1e-5);
        assert!((omega / k - (9.81 * 5.5 / std::f32::consts::TAU).sqrt()).abs() < 1e-3);
        assert!((amplitude - 0.020).abs() < 1e-7);
        // The sum never exceeds its amplitudes.
        let most: f32 = waves.waves.iter().map(|wave| wave.amplitude).sum();
        for step in 0..500_u16 {
            let t = f32::from(step) * 0.07;
            assert!(waves.height([t * 1.3, -t], t, 0.0).abs() <= most + 1e-6);
        }

        let still = WaterWaves::still();
        assert!(still.height([5.0, 5.0], 3.0, 0.5).abs() < f32::EPSILON);
        assert_eq!(still.normal([5.0, 5.0], 3.0, 0.5), [0.0, 1.0, 0.0]);
        let water = WaterProfile::default();
        let written = ron::to_string(&water).expect("it serialises");
        assert!(!written.contains("swell"), "{written}");
        let lifted = WaterProfile {
            swell: waves,
            ..water
        };
        let back: WaterProfile =
            ron::from_str(&ron::to_string(&lifted).expect("it serialises")).expect("it parses");
        assert_eq!(back, lifted);
        let mut bad = lifted;
        bad.swell.waves[2].length = 0.0;
        assert_eq!(
            bad.check("water").expect_err("no length").path,
            "water.swell.waves[2]"
        );
    }

    #[test]
    fn smart_profile_interior_mapping_and_water_validate_ranges() {
        let mut def = MaterialDefinition {
            smart: Some(SmartProfile {
                edge_wear: 0.35,
                cavity_grime: 0.45,
                moss: 0.25,
                rising_damp: 0.3,
                tint_variation: 0.12,
                micro_detail: 0.32,
            }),
            interior_mapping: Some(InteriorMapping::default()),
            water: Some(WaterProfile::default()),
            ..MaterialDefinition::default()
        };
        assert!(def.uses_surface_extension());
        assert!(def.check("materials[glass]").is_ok());

        def.smart = Some(SmartProfile {
            micro_detail: 1.4,
            ..SmartProfile::default()
        });
        assert!(def.check("materials[glass]").is_err());

        def.smart = None;
        def.interior_mapping = Some(InteriorMapping {
            room_size: [3.6, 0.0, 4.0],
            ..InteriorMapping::default()
        });
        assert!(def.check("materials[glass]").is_err());
        def.interior_mapping = Some(InteriorMapping {
            blinds: 1.2,
            ..InteriorMapping::default()
        });
        assert_eq!(
            def.check("materials[glass]").err().map(|error| error.path),
            Some("materials[glass].interior_mapping.blinds".to_owned())
        );

        def.interior_mapping = None;
        def.water = Some(WaterProfile {
            clarity: 0.0,
            ..WaterProfile::default()
        });
        assert!(def.check("materials[water]").is_err());

        def.water = Some(WaterProfile {
            flow_direction: [0.0, 0.0],
            ..WaterProfile::default()
        });
        assert!(def.check("materials[water]").is_err());

        def.water = None;
        def.parallax_depth = 0.024;
        assert!(def.uses_surface_extension());
        assert!(def.check("materials[cobble]").is_ok());
        def.parallax_depth = 0.12;
        assert!(def.check("materials[cobble]").is_err());

        def.parallax_depth = 0.0;
        def.terrain_splat = Some(TerrainSplat {
            layers: [
                "terrain:turf".into(),
                "terrain:rock".into(),
                "terrain:scree".into(),
                "terrain:road".into(),
            ],
            height_sharpness: 0.78,
            triplanar_rock: true,
        });
        assert!(def.uses_surface_extension());
        assert!(def.check("materials[terrain]").is_ok());
    }

    #[test]
    fn terrain_splat_validates_layer_references_and_rejects_recursion() {
        struct NoSlots;
        impl BoundSlots for NoSlots {
            fn bound_slots(&self) -> impl Iterator<Item = (String, &Binding)> {
                std::iter::empty()
            }
        }
        let def = MaterialDefinition {
            terrain_splat: Some(TerrainSplat {
                layers: [
                    "terrain:turf".into(),
                    "terrain:rock".into(),
                    "terrain:scree".into(),
                    "terrain:road".into(),
                ],
                height_sharpness: 0.78,
                triplanar_rock: true,
            }),
            ..MaterialDefinition::default()
        };
        let mut lib = MaterialLibrary::default();
        lib.materials.insert("terrain:splat".into(), def.clone());
        // Fails until all four referenced layer definitions exist in the library.
        assert!(lib.check_for(&NoSlots).is_err());
        for layer in [
            "terrain:turf",
            "terrain:rock",
            "terrain:scree",
            "terrain:road",
        ] {
            lib.materials
                .insert(layer.into(), MaterialDefinition::default());
        }
        assert!(lib.check_for(&NoSlots).is_ok());
        // Reject recursive splat-in-splat cycles.
        lib.materials
            .get_mut("terrain:road")
            .expect("road")
            .terrain_splat = def.terrain_splat;
        assert!(lib.check_for(&NoSlots).is_err());
    }

    #[test]
    fn subsurface_and_horizon_occlusion_validate_bounds_and_activate_extension() {
        let mut def = MaterialDefinition {
            subsurface: Some(SubsurfaceProfile {
                color: [1.15, 0.92, 0.34],
                strength: 0.48,
                distortion: 0.36,
                power: 4.5,
            }),
            horizon_occlusion: Some(1.25),
            ..MaterialDefinition::default()
        };
        assert!(def.uses_surface_extension());
        assert!(def.check("materials[leaf]").is_ok());

        def.subsurface = Some(SubsurfaceProfile {
            power: 0.5,
            ..SubsurfaceProfile::default()
        });
        assert!(def.check("materials[leaf]").is_err());

        def.subsurface = Some(SubsurfaceProfile {
            color: [2.5, 1.0, 1.0],
            ..SubsurfaceProfile::default()
        });
        assert!(def.check("materials[leaf]").is_err());

        def.subsurface = None;
        def.horizon_occlusion = Some(2.4);
        assert!(def.check("materials[leaf]").is_err());
    }

    #[test]
    fn multi_lobe_profiles_validate_bounds_and_activate_extension() {
        let base = MaterialDefinition::default();
        assert!(!base.uses_surface_extension());

        for def in [
            MaterialDefinition {
                clearcoat: Some(ClearcoatProfile::default()),
                ..MaterialDefinition::default()
            },
            MaterialDefinition {
                anisotropy: Some(AnisotropyProfile {
                    strength: -0.7,
                    rotation: 0.45,
                }),
                ..MaterialDefinition::default()
            },
            MaterialDefinition {
                sheen: Some(SheenProfile::default()),
                ..MaterialDefinition::default()
            },
            MaterialDefinition {
                stained_glass: Some(StainedGlassProfile::default()),
                ..MaterialDefinition::default()
            },
        ] {
            assert!(def.uses_surface_extension());
            assert!(def.check("materials[hero]").is_ok());
        }

        let bad_cc = MaterialDefinition {
            clearcoat: Some(ClearcoatProfile {
                strength: 0.8,
                roughness: 0.01,
            }),
            ..MaterialDefinition::default()
        };
        assert!(bad_cc.check("materials[cc]").is_err());

        let bad_aniso = MaterialDefinition {
            anisotropy: Some(AnisotropyProfile {
                strength: 1.4,
                rotation: 0.0,
            }),
            ..MaterialDefinition::default()
        };
        assert!(bad_aniso.check("materials[aniso]").is_err());

        let bad_sheen = MaterialDefinition {
            sheen: Some(SheenProfile {
                color: [2.5, 0.5, 0.5],
                roughness: 0.4,
            }),
            ..MaterialDefinition::default()
        };
        assert!(bad_sheen.check("materials[sheen]").is_err());

        let bad_glass = MaterialDefinition {
            stained_glass: Some(StainedGlassProfile {
                ior: 0.8,
                ..StainedGlassProfile::default()
            }),
            ..MaterialDefinition::default()
        };
        assert!(bad_glass.check("materials[glass]").is_err());
    }

    #[test]
    fn window_lights_deal_glazings_in_their_shares_and_check_their_ranges() {
        let lights = WindowLights {
            seed: 4242,
            ..WindowLights::default()
        };
        lights.check("lights").expect("the default is valid");
        let cuts = lights.thresholds();
        assert!(cuts.windows(2).skip(1).all(|pair| pair[0] <= pair[1]));
        assert!(cuts[3] < WindowLights::ONE);
        // Over many rows the dark share and the glazings come out near what
        // was asked for.
        let rows = 20_000;
        let mut counts = [0_usize; 4];
        let mut dark = 0;
        for row in -rows / 2..rows / 2 {
            if lights.dark_row(row) {
                dark += 1;
                assert!((0..3).all(|class| lights.glazing(row, class) == 0));
                continue;
            }
            counts[lights.glazing(row, 1)] += 1;
        }
        #[expect(clippy::cast_precision_loss, reason = "counts far under 2^24")]
        let share = |n: usize, of: usize| n as f32 / of as f32;
        let total = usize::try_from(rows).expect("positive");
        assert!(
            (share(dark, total) - lights.dark_rows).abs() < 0.02,
            "{dark}"
        );
        let lit = total - dark;
        for (count, weight) in counts.iter().zip(lights.weights) {
            assert!((share(*count, lit) - weight).abs() < 0.02, "{counts:?}");
        }
        // A class is the column modulo the class count, negative columns too.
        for row in 0..50 {
            for column in -9..9 {
                assert_eq!(
                    lights.glazing(row, column),
                    lights.glazing(row, column.rem_euclid(3))
                );
            }
        }
        // Another seed is another pattern.
        let other = WindowLights {
            seed: 4243,
            ..lights
        };
        assert!((0..64).any(|row| (0..3).any(|c| lights.glazing(row, c) != other.glazing(row, c))));
        // The bits the shader's copy of the hash has to reproduce.
        assert_eq!(
            [
                window_draw(0, 0, 0, 1),
                window_draw(7, 2, 4242, 2),
                window_draw(-5, 1, 99, 2)
            ],
            [9_719_733, 4_898_346, 5_050_368],
        );
        for bad in [
            WindowLights {
                cells: [0, 2],
                ..lights
            },
            WindowLights {
                classes: 0,
                ..lights
            },
            WindowLights {
                weights: [0.0; 4],
                ..lights
            },
            WindowLights {
                dark_rows: 1.5,
                ..lights
            },
            WindowLights {
                seed: WindowLights::ONE,
                ..lights
            },
            WindowLights {
                glazings: [[-1.0, 0.0, 0.0]; 4],
                ..lights
            },
            WindowLights {
                depth: -0.1,
                ..lights
            },
            WindowLights {
                fins: [0.4, f32::NAN],
                ..lights
            },
        ] {
            assert!(bad.check("lights").is_err(), "{bad:?}");
        }
        let definition = MaterialDefinition {
            window_lights: Some(lights),
            ..MaterialDefinition::default()
        };
        assert!(definition.uses_surface_extension());
        definition.check("materials[facade]").expect("valid");
    }
}

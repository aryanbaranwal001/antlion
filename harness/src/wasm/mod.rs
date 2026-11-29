pub mod code;
pub mod names;
pub mod spec;

use std::collections::HashMap;
use wasmparser::{Parser, Payload, RefType, TypeRef};

/// One built contract, parsed once.
pub struct Contract<'a> {
    /// The raw module.
    pub wasm: &'a [u8],
    /// Section headers, in file order.
    pub sections: Vec<Section>,
    /// Every import, of every kind.
    pub imports: Vec<(String, String)>,
    /// Function signatures from every `contractspecv0` section, joined in file order.
    pub interface: spec::Interface,
    /// The names of the exported functions, in export order.
    pub exports: Vec<String>,
    /// What the VM allocates at instantiation.
    pub layout: Layout,
    /// Every custom section's name and contents, in file order.
    pub custom: Vec<(String, &'a [u8])>,
    /// Locally defined functions, in code-section order.
    functions: Vec<code::Function>,
    /// The functions in the table, which an indirect call can reach, and the start
    /// function, which the VM runs itself.
    table_funcs: Vec<u32>,
    start: Option<u32>,
}

impl<'a> Contract<'a> {
    /// Read the module in one pass. The error says what is malformed.
    pub fn load(wasm: &'a [u8]) -> Result<Self, String> {
        let mut sections = Vec::new();
        let mut imports = Vec::new();
        let mut layout = Layout::default();
        let mut spec_bytes: Option<Vec<u8>> = None;
        let mut exports = Vec::new();
        let mut table_funcs = Vec::new();
        let mut start = None;
        let mut custom = Vec::new();
        let mut functions = Vec::new();

        // Imported function names in index order, so a call to import N can name
        // its target.
        let mut host: Vec<String> = Vec::new();
        let mut exported: HashMap<u32, String> = HashMap::new();

        let bad = |e: wasmparser::BinaryReaderError| format!("malformed wasm: {e}");
        let mut section = |name: &str, size: usize| {
            sections.push(Section {
                name: name.to_string(),
                size,
            })
        };

        for payload in Parser::new(0).parse_all(wasm) {
            match payload.map_err(bad)? {
                Payload::TypeSection(r) => section("type", r.range().len()),
                Payload::ImportSection(r) => {
                    section("import", r.range().len());
                    for im in r {
                        let im = im.map_err(bad)?;
                        imports.push((im.module.to_string(), im.name.to_string()));
                        match im.ty {
                            TypeRef::Func(_) => host.push(
                                names::host_fn_name(im.module, im.name)
                                    .map(str::to_string)
                                    .unwrap_or_else(|| format!("{}.{}", im.module, im.name)),
                            ),
                            TypeRef::Table(t) => {
                                layout.table =
                                    Some((reftype(t.element_type), limits(t.initial, t.maximum)));
                                layout.table_imported = true;
                            }
                            TypeRef::Memory(m) => {
                                layout.memory =
                                    Some(limits(m.initial as u32, m.maximum.map(|v| v as u32)));
                                layout.memory_imported = true;
                            }
                            TypeRef::Global(_) | TypeRef::Tag(_) => layout.globals += 1,
                        }
                    }
                }
                Payload::FunctionSection(r) => section("function", r.range().len()),
                Payload::TableSection(r) => {
                    section("table", r.range().len());
                    if let Some(t) = r.into_iter().next() {
                        let t = t.map_err(bad)?.ty;
                        if !layout.table_imported {
                            layout.table =
                                Some((reftype(t.element_type), limits(t.initial, t.maximum)));
                        }
                    }
                }
                Payload::MemorySection(r) => {
                    section("memory", r.range().len());
                    if let Some(m) = r.into_iter().next() {
                        let m = m.map_err(bad)?;
                        if !layout.memory_imported {
                            layout.memory =
                                Some(limits(m.initial as u32, m.maximum.map(|v| v as u32)));
                        }
                    }
                }
                Payload::TagSection(r) => section("unknown", r.range().len()),
                Payload::GlobalSection(r) => {
                    section("global", r.range().len());
                    layout.globals += r.count();
                }
                Payload::ExportSection(r) => {
                    section("export", r.range().len());
                    for e in r {
                        let e = e.map_err(bad)?;
                        if matches!(e.kind, wasmparser::ExternalKind::Func) {
                            exported.insert(e.index, e.name.to_string());
                            exports.push(e.name.to_string());
                        }
                    }
                }
                Payload::StartSection { func, range } => {
                    section("start", range.len());
                    start = Some(func);
                }
                Payload::ElementSection(r) => {
                    section("element", r.range().len());
                    for e in r.clone() {
                        if let wasmparser::ElementItems::Functions(fs) = e.map_err(bad)?.items {
                            for f in fs {
                                table_funcs.push(f.map_err(bad)?);
                            }
                        }
                    }
                }
                Payload::DataCountSection { range, .. } => section("data_count", range.len()),
                Payload::DataSection(r) => {
                    section("data", r.range().len());
                    layout.data_segments = r.count();
                    layout.data_bytes = r.range().len();
                }
                Payload::CodeSectionStart { range, .. } => section("code", range.len()),
                Payload::CodeSectionEntry(body) => {
                    let index = (host.len() + functions.len()) as u32;
                    let name = exported.get(&index).cloned();
                    functions.push(code::function(&body, index, name, &host)?);
                }
                Payload::CustomSection(r) => {
                    section(&format!("custom:{}", r.name()), r.range().len());
                    if r.name() == "contractspecv0" {
                        spec_bytes
                            .get_or_insert_with(Vec::new)
                            .extend_from_slice(r.data());
                    }
                    custom.push((r.name().to_string(), r.data()));
                }
                _ => {}
            }
        }

        Ok(Contract {
            wasm,
            sections,
            imports,
            interface: spec::parse(spec_bytes.as_deref())?,
            exports,
            layout,
            custom,
            functions,
            table_funcs,
            start,
        })
    }

    /// The local functions that `roots` can reach, by direct calls, `ref.func`, and the
    /// table of any function that makes an indirect call. `roots` are function indices.
    pub fn reachable(&self, roots: &[u32]) -> Vec<&code::Function> {
        let base = self.functions.first().map_or(0, |f| f.index);
        let local = |i: u32| {
            i.checked_sub(base)
                .and_then(|k| self.functions.get(k as usize))
        };
        let mut seen = vec![false; self.functions.len()];
        let mut stack: Vec<u32> = roots.to_vec();
        while let Some(i) = stack.pop() {
            let Some(f) = local(i) else { continue };
            let k = (i - base) as usize;
            if seen[k] {
                continue;
            }
            seen[k] = true;
            stack.extend(&f.callees);
            if f.indirect {
                stack.extend(&self.table_funcs);
            }
        }
        self.functions
            .iter()
            .zip(seen)
            .filter_map(|(f, s)| s.then_some(f))
            .collect()
    }

    /// The local functions that no export and no start function can reach.
    pub fn unreachable(&self) -> Vec<&code::Function> {
        let mut roots: Vec<u32> = self
            .functions
            .iter()
            .filter(|f| f.name.is_some())
            .map(|f| f.index)
            .collect();
        roots.extend(self.start);
        let live: Vec<u32> = self.reachable(&roots).iter().map(|f| f.index).collect();
        self.functions
            .iter()
            .filter(|f| !live.contains(&f.index))
            .collect()
    }

    /// Locally defined functions, in code-section order.
    pub fn functions(&self) -> &[code::Function] {
        &self.functions
    }
}

/// One section's name and payload size. `name` is `custom:<name>` for custom sections.
pub struct Section {
    pub name: String,
    pub size: usize,
}

/// A memory's or table's declared size. No `max` means it can grow unbounded.
#[derive(Clone, Copy)]
pub struct Limits {
    pub min: u32,
    pub max: Option<u32>,
}

fn limits(min: u32, max: Option<u32>) -> Limits {
    Limits { min, max }
}

/// What the VM allocates at instantiation, before any code runs.
#[derive(Default)]
pub struct Layout {
    pub memory: Option<Limits>,
    pub memory_imported: bool,
    pub table: Option<(&'static str, Limits)>,
    pub table_imported: bool,
    pub globals: u32,
    pub data_segments: u32,
    /// Data section payload size, segment headers included.
    pub data_bytes: usize,
}

/// A table's element type.
fn reftype(t: RefType) -> &'static str {
    if t == RefType::FUNCREF {
        "funcref"
    } else if t == RefType::EXTERNREF {
        "externref"
    } else {
        "?"
    }
}

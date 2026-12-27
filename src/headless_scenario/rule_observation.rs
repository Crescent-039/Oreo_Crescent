//! Optional evidence from the same loader that constructs an offline match.
//! No caller can inject INI passes or edit the live rules through this handle.
use super::AssetManager;
use crate::rules::{
    ini_parser::IniFile,
    native_processing::{ExtRulesHook, ExtRulesLayer, observation::PassTrace},
    retail_sources::{IniSourceIdentity, RetailRulesSources, SelectedIni},
    ruleset::RuleSet,
};
use crate::util::sha256::sha256_hex;
use std::collections::BTreeMap;

#[derive(serde::Serialize)]
pub struct RuleSource {
    file: String,
    origin: String,
    sha256: String,
    includes: Vec<RuleSource>,
    #[serde(rename = "fromMod")]
    from_mod: bool,
}

fn origin(name: &str) -> String {
    name.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

impl RuleSource {
    fn file(assets: &AssetManager, id: &IniSourceIdentity) -> Self {
        Self {
            file: origin(&id.logical_name),
            origin: origin(&id.source_archive),
            sha256: id.source_sha256.clone(),
            includes: Vec::new(),
            from_mod: assets.mod_supplies(&id.logical_name),
        }
    }

    fn selected(assets: &AssetManager, ini: &SelectedIni) -> Self {
        let mut root = Self::file(assets, &ini.source);
        root.includes = ini
            .included_sources
            .iter()
            .take(64)
            .map(|id| Self::file(assets, id))
            .collect();
        root
    }
}

#[derive(Default)]
pub struct RuleObservation {
    pub passes: PassTrace,
    pub sources: BTreeMap<&'static str, RuleSource>,
    pub mode: Option<String>,
    pub mod_module_sha256: Option<String>,
    processed: Option<IniFile>,
    art: Option<IniFile>,
}

impl RuleObservation {
    pub fn processed(&self, section: &str, key: &str) -> Option<&str> {
        self.processed.as_ref()?.section(section)?.peek_value(key)
    }

    pub fn art(&self, section: &str, key: &str) -> Option<&str> {
        self.art.as_ref()?.section(section)?.peek_value(key)
    }

    pub(super) fn startup(&mut self, assets: &AssetManager, roots: &RetailRulesSources) {
        self.sources
            .insert("rules", RuleSource::selected(assets, &roots.rulesmd));
        self.sources
            .insert("art", RuleSource::selected(assets, &roots.artmd));
        if let Some(lang) = roots.langrule.as_ref() {
            self.sources
                .insert("language", RuleSource::selected(assets, lang));
        }
    }

    pub(super) fn finish(
        &mut self,
        assets: &AssetManager,
        mode: Option<&str>,
        module: Option<&[u8]>,
        processed: &IniFile,
        art: &IniFile,
    ) {
        self.processed = Some(processed.clone());
        self.art = Some(art.clone());
        self.mod_module_sha256 = module.map(sha256_hex);
        if let Some(file) = mode.map(str::trim).filter(|s| !s.is_empty()) {
            self.mode = Some(origin(file));
            if let Some(resolved) = assets.resolve_ref(file) {
                self.sources.insert(
                    "mode",
                    RuleSource {
                        file: origin(file),
                        origin: origin(resolved.source_archive),
                        sha256: sha256_hex(resolved.bytes),
                        includes: Vec::new(),
                        from_mod: assets.mod_supplies(file),
                    },
                );
            }
        }
    }
}

/// Forward exactly the normal hook, including calls that wrote no overlay.
pub(super) struct RecordingHook<'a> {
    pub(super) modules: &'a mut dyn ExtRulesHook,
    pub(super) evidence: &'a mut RuleObservation,
}

impl ExtRulesHook for RecordingHook<'_> {
    fn runs_at(&self, layer: ExtRulesLayer) -> bool {
        self.modules.runs_at(layer)
    }

    fn on_rules(
        &mut self,
        layer: ExtRulesLayer,
        merged: &IniFile,
        rules: &RuleSet,
    ) -> Result<Option<IniFile>, String> {
        self.modules.on_rules(layer, merged, rules)
    }

    fn trace_passes(&mut self) -> Option<&mut PassTrace> {
        Some(&mut self.evidence.passes)
    }
}

// The ab-1220 text of `larp-gpu`'s `shader_cache::build`, for the shader
// cache key (see `emit::canonical_source` in `../mod.rs`): with
// `LARP_SHADER_FAST` unset the key must stay the one ab-1220 made, so
// `build` hashes each translator source with its fast-only blocks
// stripped, and this file's text restored in place of the new `build`.
// This file is not in `larp_shader::sources` (by design, like the
// by-hash data entries): it is key machinery, not translator logic.
// Included by `../mod.rs`; do not edit by hand without updating
// `canonical_source` and checking the key still matches ab-1220 with
// the switch unset.

/// `build` as ab-1220 wrote it (LF line endings; `canonical_source`
/// converts to the hashed file's endings when it splices this in).
pub(crate) const OLD_BUILD: &str = r##"fn build() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| {
        let limit = larp_shader::emit::loop_limit();
        if limit != larp_shader::emit::DEFAULT_LOOP_LIMIT {
            tracing::info!(
                limit,
                "LARP_SHADER_LOOP_LIMIT: translated loops stop sooner"
            );
        }
        let mut hash = blake3::Hasher::new();
        for source in larp_shader::sources().iter().copied().chain([include_str!("shader_cache.rs")]) {
            hash.update(&(source.len() as u64).to_le_bytes());
            hash.update(source.as_bytes());
        }
        hash.update(env!("CARGO_PKG_VERSION").as_bytes());
        hash.update(&limit.to_le_bytes());
        // So are the view heap's null slot (it differs by host GPU) and the
        // null slot that ends the title's slots there (it follows from the
        // host's own regions, `descriptor/host.rs`): a translation cached
        // with another clamp must not be served.
        crate::descriptor::host::probe_view_limit();
        hash.update(&larp_shader::emit::view_heap_limit().to_le_bytes());
        hash.update(&larp_shader::emit::view_title_limit().to_le_bytes());
        // And whether the host runs waves of 32 (wave64 programs are made
        // for them then), and the switches whose default is the host's
        // vendor (`LARP_LOOP_EXIT` and the other AMD switches): their names
        // in `SWITCHES` below see only what the environment says. Also
        // whether the host is NVIDIA's with `LARP_NV_USER_ZERO=1`, whose
        // graphics stages add the host's zero to their user-data rows
        // (`larp_shader::emit::USER_ZERO`).
        hash.update(&[
            u8::from(larp_shader::emit::host_uses_wave32()),
            u8::from(larp_shader::emit::nv_user_zero()),
            u8::from(larp_shader::emit::bvh_fences()),
            u8::from(larp_shader::emit::loop_exit()),
            u8::from(larp_shader::emit::join_edges()),
            u8::from(larp_shader::emit::mad64_carry_dwords()),
        ]);
        // And whether its waves are all of one size, where the conservative translation
        // leaves the wave-size pin out (`host_shader_conservative`).
        hash.update(&[u8::from(larp_shader::emit::pin_droppable(32)), u8::from(larp_shader::emit::pin_droppable(64))]);
        // So are the switches a translation reads: without them here a
        // run with a translator switch set is served the translations an
        // earlier run of the same executable cached with the switch unset.
        for name in larp_shader::SWITCHES {
            hash.update(name.as_bytes());
            hash.update(b"=");
            if let Some(value) = std::env::var_os(name) {
                hash.update(value.as_encoded_bytes());
            }
            hash.update(&[0]);
        }
        // And which clean-up passes ran over the translated code.
        hash.update(&larp_shader::emit::shader_opt().to_le_bytes());
        *hash.finalize().as_bytes()
    })
}"##;

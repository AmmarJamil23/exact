//! Use identical shader sources, profiles and entry points on either build path.
use windows::{
    core::{s, Error, Result, PCSTR},
    Win32::{Foundation::E_POINTER, Graphics::Direct3D::Fxc::D3DCompile},
};

pub(super) fn programs() -> Result<(Vec<u8>, Vec<u8>)> {
    Ok((
        shader(s!("vertex"), s!("vs_5_0"))?,
        shader(s!("pixel"), s!("ps_5_0"))?,
    ))
}

fn shader(entry: PCSTR, profile: PCSTR) -> Result<Vec<u8>> {
    const SOURCE: &[u8] = include_bytes!("quads.hlsl");
    let mut code = None;
    unsafe {
        D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            None,
            None,
            None,
            entry,
            profile,
            0,
            0,
            &mut code,
            None,
        )?;
        let blob = code.ok_or_else(|| Error::from(E_POINTER))?;
        Ok(
            std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())
                .to_vec(),
        )
    }
}

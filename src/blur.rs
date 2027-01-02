use windows::{
    Foundation::{IPropertyValue, PropertyValue},
    Graphics::Effects::{
        IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl,
    },
    Win32::{Foundation::E_INVALIDARG, System::WinRT::Graphics::Direct2D::*},
    UI::Composition::{
        CompositionBackdropBrush, CompositionEffectBrush, CompositionEffectSourceParameter,
        Compositor,
    },
};
use windows_core::{implement, Interface, Result, GUID, HSTRING, PCWSTR};

// D2D Gaussian blur descriptor consumed by Windows Composition.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Gaussian(IGraphicsEffectSource);
impl IGraphicsEffectSource_Impl for Gaussian_Impl {}
impl IGraphicsEffect_Impl for Gaussian_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok("Blur".into())
    }
    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Err(E_INVALIDARG.into())
    }
}
impl IGraphicsEffectD2D1Interop_Impl for Gaussian_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(GUID::from_u128(0x1feb6d69_2fe6_4ac9_8c58_1d7f93e7a6a5))
    }
    fn GetNamedPropertyMapping(
        &self,
        name: &PCWSTR,
        index: *mut u32,
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        if index.is_null()
            || mapping.is_null()
            || name.is_null()
            // SAFETY: D2D supplies a NUL-terminated property name for this
            // callback. The null check short-circuits before reading it.
            || unsafe { name.as_wide() != windows_core::w!("StandardDeviation").as_wide() }
        {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: both non-null output pointers are writable for the
        // duration of the D2D property mapping callback.
        unsafe {
            *index = 0;
            *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
        }
        Ok(())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }
    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match index {
            0 => PropertyValue::CreateSingle(0.)?.cast(),
            1 => PropertyValue::CreateUInt32(1)?.cast(), // balanced
            2 => PropertyValue::CreateUInt32(1)?.cast(), // hard border
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index == 0 {
            Ok(self.0.clone())
        } else {
            Err(E_INVALIDARG.into())
        }
    }
}
pub(super) fn create(
    comp: &Compositor,
    source: &CompositionBackdropBrush,
) -> Result<CompositionEffectBrush> {
    let input = HSTRING::from("Backdrop");
    let effect: IGraphicsEffect =
        Gaussian(CompositionEffectSourceParameter::Create(&input)?.cast()?).into();
    let props = windows_collections::IIterable::from(vec![HSTRING::from("Blur.StandardDeviation")]);
    let brush = comp
        .CreateEffectFactoryWithProperties(&effect, &props)?
        .CreateBrush()?;
    brush.SetSourceParameter(&input, source)?;
    Ok(brush)
}

pub(super) fn apply(brush: &CompositionEffectBrush, strength: usize) -> Result<()> {
    let sigma = strength.saturating_sub(30) as f32 * 0.45;
    brush
        .Properties()?
        .InsertScalar(&"Blur.StandardDeviation".into(), sigma)
}

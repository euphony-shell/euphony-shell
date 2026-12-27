use std::io::Cursor;

use pipewire::spa::{
    param::{
        ParamType,
        format::{FormatProperties, MediaSubtype, MediaType},
        video::VideoFormat,
    },
    pod::{Object, Property, Value, object, property, serialize::PodSerializer},
    sys,
    utils::{Fraction, Rectangle, SpaTypes},
};

pub const RATE: u32 = 60;
pub const PIXEL: usize = 4;
const BUFFERS: i32 = 4;

pub fn pack(object: Object) -> Vec<u8> {
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(object))
        .map(|(cursor, _)| cursor.into_inner())
        .unwrap_or_default()
}

pub fn looks((width, height): (u32, u32)) -> Vec<u8> {
    let still = Fraction { num: 0, denom: 1 };
    let most = Fraction {
        num: RATE,
        denom: 1,
    };
    pack(object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        property!(FormatProperties::MediaType, Id, MediaType::Video),
        property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::RGBx,
            VideoFormat::RGBx,
            VideoFormat::RGBA
        ),
        property!(
            FormatProperties::VideoSize,
            Rectangle,
            Rectangle { width, height }
        ),
        property!(FormatProperties::VideoFramerate, Fraction, still),
        property!(
            FormatProperties::VideoMaxFramerate,
            Choice,
            Range,
            Fraction,
            most,
            Fraction { num: 1, denom: 1 },
            most
        ),
    ))
}

pub fn room((width, height): (u32, u32)) -> Vec<u8> {
    let stride = width as i32 * PIXEL as i32;
    let whole = |key, value| Property::new(key, Value::Int(value));
    pack(Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            whole(sys::SPA_PARAM_BUFFERS_buffers, BUFFERS),
            whole(sys::SPA_PARAM_BUFFERS_blocks, 1),
            whole(sys::SPA_PARAM_BUFFERS_size, stride * height as i32),
            whole(sys::SPA_PARAM_BUFFERS_stride, stride),
        ],
    })
}

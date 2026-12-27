use std::collections::HashMap;

use zbus::{Connection, Message, OwnedObjectPath, OwnedVariant};

const OBJECTS: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

pub type Properties = HashMap<String, OwnedVariant>;
pub type Objects = HashMap<OwnedObjectPath, HashMap<String, Properties>>;

pub async fn objects(connection: &Connection, service: &str, root: &str) -> zbus::Result<Objects> {
    let answer = connection
        .call_method(Some(service), root, Some(OBJECTS), "GetManagedObjects", &())
        .await?;
    answer.body().deserialize()
}

pub async fn set(
    connection: &Connection,
    service: &str,
    path: &str,
    (interface, name): (&str, &str),
    value: bool,
) -> zbus::Result<()> {
    let value = zbus::Variant::from(value);
    connection
        .call_method(
            Some(service),
            path,
            Some(PROPERTIES),
            "Set",
            &(interface, name, value),
        )
        .await
        .map(drop)
}

pub fn words(properties: &Properties, name: &str) -> Option<String> {
    let value = properties.get(name)?;
    <&str>::try_from(&**value).ok().map(str::to_owned)
}

pub fn flag(properties: &Properties, name: &str) -> bool {
    let value = properties.get(name);
    value.is_some_and(|value| bool::try_from(&**value).unwrap_or(false))
}

pub fn number(properties: &Properties, name: &str) -> Option<u32> {
    let value = &**properties.get(name)?;
    let small = || u8::try_from(value).ok().map(u32::from);
    u32::try_from(value).ok().or_else(small)
}

pub fn path(properties: &Properties, name: &str) -> Option<String> {
    let value = properties.get(name)?.try_clone().ok()?;
    let path = OwnedObjectPath::try_from(value).ok()?;
    (path.as_str() != "/").then(|| path.to_string())
}

pub fn paths(properties: &Properties, name: &str) -> Vec<String> {
    let value = properties
        .get(name)
        .and_then(|value| value.try_clone().ok());
    let paths = value.and_then(|value| Vec::<OwnedObjectPath>::try_from(value).ok());
    let paths = paths.unwrap_or_default();
    paths.iter().map(ToString::to_string).collect()
}

pub fn bytes(properties: &Properties, name: &str) -> Vec<u8> {
    let value = properties
        .get(name)
        .and_then(|value| value.try_clone().ok());
    value
        .and_then(|value| Vec::<u8>::try_from(value).ok())
        .unwrap_or_default()
}

pub fn made(answer: &Message) -> zbus::Result<OwnedObjectPath> {
    answer.body().deserialize()
}

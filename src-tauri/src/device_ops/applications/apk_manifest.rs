const XML: u16 = 0x0003;
const STRING_POOL: u16 = 0x0001;
const START_NAMESPACE: u16 = 0x0100;
const END_NAMESPACE: u16 = 0x0101;
const START_ELEMENT: u16 = 0x0102;
const END_ELEMENT: u16 = 0x0103;
const CDATA: u16 = 0x0104;
const RESOURCE_MAP: u16 = 0x0180;
const ABSENT: u32 = u32::MAX;
const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}
fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

struct Chunk<'a> {
    kind: u16,
    header: usize,
    bytes: &'a [u8],
}
impl<'a> Chunk<'a> {
    fn read(bytes: &'a [u8]) -> Option<Self> {
        let kind = u16_at(bytes, 0)?;
        let header = u16_at(bytes, 2)? as usize;
        let length = u32_at(bytes, 4)? as usize;
        if header < 8 || length < header || length % 4 != 0 {
            return None;
        }
        Some(Self {
            kind,
            header,
            bytes: bytes.get(..length)?,
        })
    }
}

struct Pool<'a> {
    offsets: &'a [u8],
    strings: &'a [u8],
    utf8: bool,
}

impl<'a> Pool<'a> {
    fn read(chunk: &Chunk<'a>) -> Option<Self> {
        let data = chunk.bytes;
        if chunk.header < 28 {
            return None;
        }
        let count = u32_at(data, 8)? as usize;
        let style_count = u32_at(data, 12)? as usize;
        let flags = u32_at(data, 16)?;
        let start = u32_at(data, 20)? as usize;
        let style_start = u32_at(data, 24)? as usize;
        let end = chunk.header.checked_add(count.checked_mul(4)?)?;
        if end.checked_add(style_count.checked_mul(4)?)? > start {
            return None;
        }
        let styles = if style_start == 0 {
            data.len()
        } else {
            style_start
        };
        Some(Self {
            offsets: data.get(chunk.header..end)?,
            strings: data.get(start..styles)?,
            utf8: flags & 0x100 != 0,
        })
    }

    fn entry(&self, id: u32) -> Option<&[u8]> {
        let at = u32_at(self.offsets, (id as usize).checked_mul(4)?)? as usize;
        let tail = self.strings.get(at..)?;
        if self.utf8 {
            let (_, characters) = short_utf8(tail)?;
            let (length, width) = short_utf8(tail.get(characters..)?)?;
            let start = characters + width;
            let end = start.checked_add(length)?;
            (*tail.get(end)? == 0).then_some(tail.get(start..end)?)
        } else {
            let head = u16_at(tail, 0)? as usize;
            let (width, length) = if head & 0x8000 == 0 {
                (2usize, head)
            } else {
                (4, ((head & 0x7fff) << 16) | (u16_at(tail, 2)? as usize))
            };
            let end = width.checked_add(length.checked_mul(2)?)?;
            (u16_at(tail, end)? == 0).then_some(tail.get(width..end)?)
        }
    }

    fn optional(&self, id: u32) -> Option<()> {
        if id != ABSENT {
            self.entry(id)?;
        }
        Some(())
    }

    fn string(&self, id: u32) -> Option<String> {
        let entry = self.entry(id)?;
        if self.utf8 {
            std::str::from_utf8(entry).ok().map(str::to_owned)
        } else {
            let units = entry
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>();
            String::from_utf16(&units).ok()
        }
    }
}

fn short_utf8(bytes: &[u8]) -> Option<(usize, usize)> {
    let head = *bytes.first()? as usize;
    Some(if head & 0x80 == 0 {
        (head, 1)
    } else {
        (((head & 0x7f) << 8) | (*bytes.get(1)? as usize), 2)
    })
}

fn typed_string(value: &[u8], strings: &Pool<'_>) -> Option<Option<u32>> {
    let kind = *value.get(3)?;
    if u16_at(value, 0)? != 8 || *value.get(2)? != 0 {
        return None;
    }
    let data = u32_at(value, 4)?;
    match kind {
        3 => {
            strings.entry(data)?;
            Some(Some(data))
        }
        0 if data <= 1 => Some(None),
        1..=2 | 4..=8 | 0x10..=0x12 | 0x1c..=0x1f => Some(None),
        _ => None,
    }
}

fn sdk_value(name: &str, kind: u8) -> bool {
    match name {
        "minSdkVersion" | "targetSdkVersion" => matches!(kind, 3 | 0x10 | 0x11),
        "minSdkVersionFull" => kind == 3,
        "maxSdkVersion" => matches!(kind, 0x10 | 0x11),
        _ => true,
    }
}

fn attrs(ext: &[u8], strings: &Pool<'_>, manifest: bool, uses_sdk: bool) -> Option<Option<String>> {
    let start = u16_at(ext, 8)? as usize;
    let width = u16_at(ext, 10)? as usize;
    let count = u16_at(ext, 12)? as usize;
    if start < 20
        || width < 20
        || [14, 16, 18]
            .iter()
            .any(|&at| u16_at(ext, at).is_none_or(|index| index as usize > count))
    {
        return None;
    }
    let mut result = None;
    for record in ext
        .get(start..start.checked_add(width.checked_mul(count)?)?)?
        .chunks_exact(width)
    {
        let namespace = u32_at(record, 0)?;
        let name = strings.string(u32_at(record, 4)?)?;
        let raw = u32_at(record, 8)?;
        strings.optional(namespace)?;
        strings.optional(raw)?;
        let encoded = record.get(12..)?;
        let value = typed_string(encoded, strings)?;
        if uses_sdk
            && namespace != ABSENT
            && strings.string(namespace)? == ANDROID_NS
            && !sdk_value(&name, encoded[3])
        {
            return None;
        }
        if !manifest || namespace != ABSENT || name != "package" {
            continue;
        }
        if result.is_some() {
            return None;
        }
        let package = strings.string(value?)?;
        if (raw != ABSENT && strings.string(raw)? != package)
            || !crate::custom_scripts::package_name(&package)
        {
            return None;
        }
        result = Some(package);
    }
    Some(result)
}

pub(super) fn package(bytes: &[u8]) -> Option<String> {
    let root = Chunk::read(bytes)?;
    if root.kind != XML || root.bytes.len() != bytes.len() {
        return None;
    }
    let mut at = root.header;
    let mut elements = Vec::new();
    let mut namespaces = Vec::new();
    let mut strings = None;
    let mut package = None;
    while at < bytes.len() {
        let chunk = Chunk::read(bytes.get(at..)?)?;
        at = at.checked_add(chunk.bytes.len())?;
        if chunk.kind == STRING_POOL && strings.is_none() {
            strings = Some(Pool::read(&chunk)?);
            continue;
        }
        let pool = strings.as_ref()?;
        let ext = chunk.bytes.get(chunk.header..)?;
        if chunk.kind == RESOURCE_MAP && package.is_none() {
            if ext.len() > pool.offsets.len() || ext.len() % 4 != 0 {
                return None;
            }
            continue;
        }
        if chunk.header < 16 {
            return None;
        }
        pool.optional(u32_at(chunk.bytes, 12)?)?;
        match chunk.kind {
            START_NAMESPACE | END_NAMESPACE => {
                let prefix = u32_at(ext, 0)?;
                let uri = u32_at(ext, 4)?;
                pool.optional(prefix)?;
                pool.entry(uri)?;
                let namespace = (elements.len(), prefix, uri);
                if chunk.kind == START_NAMESPACE {
                    namespaces.push(namespace);
                } else if namespaces.pop()? != namespace {
                    return None;
                }
            }
            START_ELEMENT | END_ELEMENT => {
                let namespace = u32_at(ext, 0)?;
                let id = u32_at(ext, 4)?;
                let name = pool.string(id)?;
                if name.is_empty() {
                    return None;
                }
                pool.optional(namespace)?;
                if chunk.kind == END_ELEMENT {
                    if elements.pop()? != (namespace, id) {
                        return None;
                    }
                    continue;
                }
                let manifest = elements.is_empty();
                if manifest && (package.is_some() || name != "manifest" || namespace != ABSENT) {
                    return None;
                }
                let uses_sdk = elements.len() == 1 && name == "uses-sdk" && namespace == ABSENT;
                let value = attrs(ext, pool, manifest, uses_sdk)?;
                if manifest {
                    package = Some(value?);
                }
                elements.push((namespace, id));
            }
            CDATA if !elements.is_empty() => {
                pool.entry(u32_at(ext, 0)?)?;
                typed_string(ext.get(4..)?, pool)?;
            }
            _ => return None,
        }
    }
    if !elements.is_empty() || !namespaces.is_empty() {
        return None;
    }
    package
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_accept_android_integers_and_reject_unknown_types() {
        let pool = Pool {
            offsets: &[],
            strings: &[],
            utf8: true,
        };
        assert_eq!(
            typed_string(&[8, 0, 0, 0x10, 24, 0, 0, 0], &pool),
            Some(None)
        );
        assert_eq!(typed_string(&[8, 0, 0, 0xff, 24, 0, 0, 0], &pool), None);
        assert!(sdk_value("minSdkVersion", 0x10));
        assert!(sdk_value("targetSdkVersion", 3));
        assert!(!sdk_value("minSdkVersion", 4));
    }
}

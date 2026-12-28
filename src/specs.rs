use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{BufRead, BufReader},
    path::Path,
};

use crate::folder::{room, size_words};

const DEVICES: &str = "/usr/share/misc/pci.ids";

pub type Specs = Vec<(&'static str, String)>;

pub fn gather() -> Specs {
    let read = |path: &str| {
        let words = fs::read_to_string(path).ok()?;
        Some(words.trim().to_owned()).filter(|words| !words.is_empty())
    };
    let maker = read("/sys/class/dmi/id/sys_vendor").unwrap_or_default();
    let model = ["product_version", "product_name"].map(|name| {
        let path = format!("/sys/class/dmi/id/{name}");
        read(&path)
    });
    let system = read("/etc/os-release").and_then(|words| {
        let line = words
            .lines()
            .find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
        Some(line.trim_matches('"').to_owned())
    });
    let mut specs = vec![
        ("Model", model_name(&maker, model)),
        (
            "Processor",
            read("/proc/cpuinfo").and_then(|words| processor(&words)),
        ),
    ];
    let cards = graphics(Path::new("/sys/class/drm"), Path::new(DEVICES));
    specs.extend(cards.into_iter().map(|card| ("Graphics", Some(card))));
    specs.extend([
        (
            "Memory",
            read("/proc/meminfo").and_then(|words| memory(&words)),
        ),
        (
            "Storage",
            room(Path::new("/"))
                .map(|(free, whole)| format!("{} free of {}", size_words(free), size_words(whole))),
        ),
        ("System", system),
        ("Kernel", read("/proc/sys/kernel/osrelease")),
        ("Name on the network", read("/proc/sys/kernel/hostname")),
    ]);
    let known = specs.into_iter();
    known
        .filter_map(|(name, words)| Some((name, words?)))
        .collect()
}

fn model_name(maker: &str, [version, name]: [Option<String>; 2]) -> Option<String> {
    let spoken = |words: &String| words.contains(' ') && !words.contains("O.E.M");
    let model = version.filter(spoken).or(name)?;
    Some(format!("{maker} {model}").trim().to_owned())
}

fn processor(words: &str) -> Option<String> {
    let line = words.lines().find(|line| line.starts_with("model name"))?;
    let name = line.split_once(':')?.1.replace("(R)", "");
    let name = name.replace("(TM)", "").replace(" CPU", "");
    let name = name.split('@').next()?;
    Some(name.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn memory(words: &str) -> Option<String> {
    let line = words
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?;
    let kilobytes: f64 = line.split_whitespace().next()?.parse().ok()?;
    Some(format!("{:.1} GB", kilobytes / 1024.0 / 1024.0))
}

fn graphics(cards: &Path, names: &Path) -> Vec<String> {
    let entries = fs::read_dir(cards).into_iter().flatten().flatten();
    let cards: BTreeSet<(String, [String; 2])> = entries
        .filter_map(|card| {
            let name = card.file_name().into_string().ok()?;
            let number = name.strip_prefix("card")?;
            if !number.bytes().all(|letter| letter.is_ascii_digit()) {
                return None;
            }
            let read = |file: &str| {
                let words = fs::read_to_string(card.path().join("device").join(file)).ok()?;
                Some(words.trim().trim_start_matches("0x").to_owned())
            };
            Some((name, [read("vendor")?, read("device")?]))
        })
        .collect();
    let known = cards
        .into_iter()
        .filter_map(|(_, card)| card_name(names, &card));
    known.collect()
}

fn card_name(names: &Path, [maker, device]: &[String; 2]) -> Option<String> {
    let mut lines = BufReader::new(File::open(names).ok()?).split(b'\n');
    let mut line = move || Some(String::from_utf8_lossy(&lines.next()?.ok()?).into_owned());
    let short = |words: &str| {
        let inside = words
            .rsplit_once('[')
            .and_then(|(_, it)| it.split_once(']'));
        inside.map_or(words.trim(), |(it, _)| it).to_owned()
    };
    let maker = loop {
        let line = line()?;
        if let Some(name) = line.strip_prefix(maker.as_str()) {
            let name = short(name);
            break name
                .strip_suffix(" Corporation")
                .unwrap_or(&name)
                .to_owned();
        }
    };
    loop {
        let line = line()?;
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let entry = line.strip_prefix('\t')?;
        if let Some(name) = entry.strip_prefix(device.as_str()) {
            return Some(format!("{maker} {}", short(name)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_processor_is_told_without_its_marks() {
        let words = "processor : 0\nmodel name\t: 12th Gen Intel(R) Core(TM) i5-12450HX\n";
        assert_eq!(processor(words).unwrap(), "12th Gen Intel Core i5-12450HX");
        let words = "model name : Intel(R) Xeon(R) CPU E5 @ 2.20GHz";
        assert_eq!(processor(words).unwrap(), "Intel Xeon E5");
        assert_eq!(processor("nothing"), None);
        assert_eq!(memory("MemTotal:  16107848 kB\n").unwrap(), "15.4 GB");
    }

    #[test]
    fn a_model_prefers_the_name_people_use() {
        let some = |words: &str| Some(words.to_owned());
        let lenovo = model_name("LENOVO", [some("LOQ 15IAX9E"), some("83LK")]);
        assert_eq!(lenovo.unwrap(), "LENOVO LOQ 15IAX9E");
        let other = model_name("Dell Inc.", [some("1.0"), some("XPS 13")]);
        assert_eq!(other.unwrap(), "Dell Inc. XPS 13");
        assert_eq!(model_name("Dell Inc.", [None, None]), None);
    }

    #[test]
    fn a_graphics_card_is_found_by_its_number() {
        let folder = std::env::temp_dir().join(format!("euphony-specs-{}", std::process::id()));
        for (card, maker, device) in [("card0", "0x8086", "0x468b"), ("card1", "0x10de", "0xffff")]
        {
            let device_folder = folder.join(card).join("device");
            fs::create_dir_all(&device_folder).unwrap();
            fs::write(device_folder.join("vendor"), format!("{maker}\n")).unwrap();
            fs::write(device_folder.join("device"), format!("{device}\n")).unwrap();
        }
        fs::create_dir_all(folder.join("card0-eDP-1")).unwrap();
        let names = folder.join("names");
        let list = "# list\n10de  NVIDIA Corporation\n\t468b  Wrong [Wrong]\n\
                    8086  Intel Corporation\n\t1111  Other\n\t\t17aa 1  Sub\n\
                    \t468b  Alder Lake [UHD Graphics]\n";
        fs::write(&names, list).unwrap();
        assert_eq!(graphics(&folder, &names), ["Intel UHD Graphics"]);
        fs::remove_dir_all(folder).unwrap();
    }
}

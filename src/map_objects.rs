//! Placeable regional illustrations using the shared marker and stroke renderers.
use crate::{
    amenity_animation,
    geo::LonLat,
    project::{Layer, LayerMeta},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Country {
    Myanmar,
    Thailand,
    Both,
}

impl Country {
    fn label(self) -> &'static str {
        match self {
            Self::Myanmar => "Myanmar",
            Self::Thailand => "Thailand",
            Self::Both => "Myanmar and Thailand",
        }
    }
}

pub(crate) struct Object {
    key: &'static str,
    country: Country,
    aliases: &'static str,
}

const fn object(key: &'static str, country: Country, aliases: &'static str) -> Object {
    Object {
        key,
        country,
        aliases,
    }
}

use Country::{Both, Myanmar, Thailand};

const OBJECTS: &[Object] = &[
    object("draw:stupa", Myanmar, "Bagan pagoda ဘုရား"),
    object("draw:temple", Thailand, "wat วัด"),
    object("draw:tuk-tuk", Thailand, "Bangkok rickshaw ตุ๊กตุ๊ก"),
    object(
        "draw:long-tail",
        Thailand,
        "longtail rua hang yao เรือหางยาว",
    ),
    object("draw:sampan", Both, "paddling river boat canoe လှေ"),
    object("draw:ferry", Both, "Yangon Dala Bangkok commuter boat"),
    object("draw:city-bus", Both, "public transit coach"),
    object("draw:motor-scooter", Both, "scooter motorbike motorcycle"),
    object("draw:railway", Both, "passenger train railway รถไฟ ရထား"),
    object("draw:rail-station", Both, "rail depot passenger station"),
    object("draw:market", Both, "street shop ဈေး ตลาด"),
    object("draw:shophouse", Both, "old town shop commercial property"),
    object("draw:teak-house", Both, "timber stilt property home"),
    object("draw:monastery", Myanmar, "wooden monastery ဘုန်းကြီးကျောင်း"),
    object("draw:parasols", Myanmar, "Pathein umbrella craft ပုသိမ်ထီး"),
    object("draw:hsaing", Myanmar, "hsaing waing ဆိုင်းဝိုင်း"),
    object("draw:saung", Myanmar, "saung gauk စောင်း"),
    object("draw:khon-mask", Thailand, "Khon dance โขน"),
    object("draw:floating-lantern", Thailand, "Loy Krathong ลอยกระทง"),
    object("draw:lantern", Thailand, "Chiang Mai Yi Peng ยี่เป็ง"),
    object(
        "draw:rice-terraces",
        Both,
        "paddy farming highlands agriculture",
    ),
    object("draw:tea-slope", Both, "tea estate hillside agriculture"),
    object("draw:karst-island", Both, "Andaman coast limestone island"),
    object("draw:mangrove", Both, "wetland coast estuary forest"),
    object("draw:bridge", Both, "Thanlwin Chao Phraya တံတား สะพาน"),
    object("draw:waterfall", Both, ""),
    object("draw:mountains", Both, ""),
    object("draw:forest", Both, ""),
    object("draw:hydropower", Both, ""),
    object("draw:solar", Both, ""),
    object("draw:gem", Both, ""),
    object("draw:elephant", Both, "ဆင် ช้าง"),
    object("draw:gong", Both, ""),
    object("draw:woven-basket", Both, ""),
    object("draw:buddha-statue", Both, ""),
    object("draw:museum", Both, ""),
    object("draw:stone-gateway", Both, "Bagan Ayutthaya heritage gate"),
    object("draw:bronze-bell", Both, ""),
    object(
        "draw:airliner",
        Both,
        "Yangon Bangkok Mandalay Chiang Mai လေယာဉ် เครื่องบิน",
    ),
    object("draw:pickup", Both, ""),
    object("draw:bike", Both, ""),
    object(
        "draw:container-ship",
        Both,
        "Thilawa Laem Chabang shipping port ဆိပ်ကမ်း ท่าเรือ",
    ),
    object("draw:rail-crossing", Both, ""),
    object("draw:airport-tower", Both, ""),
    object("draw:road-tunnel", Both, ""),
    object("draw:clinic", Both, ""),
    object("draw:school", Both, ""),
    object("draw:library", Both, ""),
    object("draw:hotel", Both, ""),
    object("draw:farmhouse", Both, ""),
    object("draw:post-office", Both, ""),
    object("draw:warehouse", Both, "ကုန်လှောင်ရုံ โกดัง"),
    object("draw:greenhouse", Both, ""),
    object("draw:apartment", Both, ""),
    object("draw:meandering-river", Both, ""),
    object("draw:cave", Both, ""),
    object("draw:lake", Both, ""),
    object("draw:palms", Both, ""),
    object("draw:wetland", Both, ""),
    object("draw:beach", Both, "ကမ်းခြေ ชายหาด"),
    object("draw:bamboo-grove", Both, ""),
    object("draw:sea-turtle", Both, ""),
    object("draw:floodplain", Both, "flood disaster ရေကြီး น้ำท่วม"),
    object("draw:earthquake", Both, "seismic hazard ငလျင် แผ่นดินไหว"),
    object("draw:wind-turbine", Both, ""),
    object("draw:water-tower", Both, ""),
    object("draw:spillway", Both, ""),
    object("draw:sluice", Both, ""),
    object("draw:reservoir-gauge", Both, ""),
    object("draw:pylon", Both, ""),
    object("draw:power-station", Both, ""),
    object("draw:irrigation", Both, ""),
    object("draw:rain-gauge", Both, ""),
    object("draw:sewage", Both, ""),
    object(
        "draw:pipeline",
        Both,
        "natural gas oil pipeline ဓာတ်ငွေ့ ท่อก๊าซ",
    ),
    object("draw:battery-bank", Both, ""),
    object("draw:money-exchange", Both, "kyat baht ကျပ် บาท"),
    object("draw:street-food", Both, "လမ်းဘေးအစားအစာ อาหารริมทาง"),
    object("draw:tea-shop", Both, "လက်ဖက်ရည် ร้านชา"),
    object("draw:noodle-bowl", Both, ""),
    object("draw:weaving", Both, ""),
    object("draw:mechanic", Both, ""),
    object("draw:fuel-pump", Both, "petrol fuel oil ရေနံ น้ำมัน"),
    object("draw:rice-sack", Both, ""),
    object("draw:fish-market", Both, ""),
    object("draw:parcel", Both, ""),
    object("draw:quarry", Both, ""),
    object("draw:shop-sign", Both, ""),
    object("draw:viewpoint", Both, "ရှုခင်း จุดชมวิว"),
    object("draw:trail-sign", Both, ""),
    object("draw:camp-tent", Both, ""),
    object("draw:kayak", Both, ""),
    object("draw:football-pitch", Both, ""),
    object("draw:takraw-ball", Both, "chinlone ခြင်းလုံး ตะกร้อ"),
    object("draw:boxing-glove", Both, "Lethwei Muay Thai လက်ဝှေ့ มวยไทย"),
    object("draw:diving", Both, ""),
    object("draw:bike-park", Both, ""),
    object("draw:binoculars", Both, ""),
    object("draw:floating-pier", Both, ""),
    object("draw:suitcase", Both, ""),
    object("draw:rice-farmer", Both, "လယ်သမား ชาวนา"),
    object("draw:walker", Both, "นักเดินทาง"),
    object("draw:market-vendor", Both, "ဈေးသည် แม่ค้า"),
    object("draw:monsoon", Both, "မုတ်သုံ มรสุม"),
    object("draw:sunrise", Both, "နေထွက် พระอาทิตย์ขึ้น"),
    object("draw:wind-gust", Both, "လေแรง ลมกระโชก"),
    object("draw:bagan-gateway", Myanmar, "ပုဂံ မြို့တံခါး"),
    object("draw:ayutthaya-prang", Thailand, "อยุธยา พระปรางค์"),
    object("draw:kyat-notes", Myanmar, "ကျပ် ငွေစက္ကူ"),
    object("draw:baht-coins", Thailand, "บาท เหรียญ"),
    object("draw:landslide", Both, "မြေပြို ดินถล่ม"),
    object("draw:flood-warning", Both, "ရေကြီး น้ำท่วม"),
];

impl Object {
    fn amenity(&self) -> &'static crate::amenities::Amenity {
        crate::amenities::find(self.key).expect("catalogue key has marker artwork")
    }

    /// Country, local names and category synonyms searched along with the amenity's own text.
    fn search_text(&self) -> String {
        let category_alias = match self.amenity().category {
            "Energy & Industry" => "utilities extractive industry",
            "Recreation & Tourism" => "sports travel",
            _ => "",
        };
        format!("{} {} {category_alias}", self.country.label(), self.aliases)
    }

    pub(crate) fn name(&self) -> &'static str {
        self.amenity().name
    }

    pub(crate) fn layer(&self, center: LonLat, time: f32) -> (Layer, LayerMeta) {
        let color = crate::amenities::category_color(self.amenity().category);
        let mut marker = Layer::new_marker(center, String::new(), color, time);
        if let Layer::Marker { icon, size, .. } = &mut marker {
            *icon = self.key.into();
            *size = 96.0;
        }
        let meta = LayerMeta {
            name: self.name().into(),
            amenity_animation: Some(amenity_animation::Style {
                entrance: amenity_animation::Entrance::Instant,
                motion: amenity_animation::Motion::Still,
                accent: color,
                badge: false,
                ..Default::default()
            }),
            ..Default::default()
        };
        (marker, meta)
    }
}

#[cfg(test)]
fn search(
    query: &str,
    country: Option<Country>,
    category: Option<&str>,
) -> impl Iterator<Item = &'static Object> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    OBJECTS.iter().filter(move |object| {
        let amenity = object.amenity();
        if !country.is_none_or(|country| object.country == Both || object.country == country)
            || !category.is_none_or(|category| amenity.category == category)
        {
            return false;
        }
        let text = format!(
            "{} {} {} {}",
            amenity.name,
            amenity.category,
            amenity.tags,
            object.search_text()
        )
        .to_lowercase();
        words.iter().all(|word| text.contains(word))
    })
}

/// The map object drawn with this icon key, if any.
pub(crate) fn find(key: &str) -> Option<&'static Object> {
    OBJECTS.iter().find(|object| object.key == key)
}

/// The icon library: every amenity icon and animated drawing, by kind (`Some(true)` = animated) and
/// category. Regional objects also match their country and Burmese or Thai names.
pub(crate) fn library(
    query: &str,
    category: Option<&str>,
    animated: Option<bool>,
) -> Vec<&'static crate::amenities::Amenity> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    crate::amenities::search("", category, false)
        .into_iter()
        .filter(|a| animated.is_none_or(|on| crate::amenities::is_animated(a.key) == on))
        .filter(|a| {
            let extra = find(a.key).map(Object::search_text).unwrap_or_default();
            let text = format!("{} {} {} {extra}", a.name, a.category, a.tags).to_lowercase();
            words.iter().all(|word| text.contains(word))
        })
        .collect()
}

#[cfg(test)]
pub(crate) fn fixture_object(key: &str) -> &'static Object {
    OBJECTS.iter().find(|object| object.key == key).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_library_filters_by_kind_and_finds_objects_by_alias() {
        let animated = library("", None, Some(true));
        let icons = library("", None, Some(false));
        assert!(!animated.is_empty() && !icons.is_empty());
        assert!(
            animated
                .iter()
                .all(|a| crate::amenities::is_animated(a.key))
        );
        assert!(icons.iter().all(|a| !crate::amenities::is_animated(a.key)));
        assert_eq!(library("", None, None).len(), animated.len() + icons.len());
        assert!(
            library("ตุ๊กตุ๊ก", None, None)
                .iter()
                .any(|a| a.key == "draw:tuk-tuk"),
            "Thai alias"
        );
        assert!(
            library("thailand rickshaw", None, Some(true))
                .iter()
                .any(|a| a.key == "draw:tuk-tuk"),
            "country"
        );
        assert!(
            library("", Some("Transport"), None)
                .iter()
                .all(|a| a.category == "Transport")
        );
        assert!(find("draw:tuk-tuk").is_some() && find(crate::theme::icon::STAR).is_none());
    }

    #[test]
    fn every_object_has_original_artwork_and_regional_search_matches() {
        let mut keys = std::collections::HashSet::new();
        for object in search("", None, None) {
            assert!(keys.insert(object.key));
            assert!(crate::amenity_animation::drawing(object.key).is_some());
            assert!(crate::amenities::svg_png(object.key).is_some());
            assert!(
                search(
                    object.name(),
                    Some(object.country),
                    Some(object.amenity().category)
                )
                .any(|found| found.key == object.key)
            );
        }
        assert_eq!(search("รถไฟ", Some(Thailand), Some("Transport")).count(), 1);
        assert_eq!(search("Pathein", Some(Thailand), None).count(), 0);
        assert_eq!(
            search("Pathein", Some(Myanmar), Some("Religion & Culture")).count(),
            1
        );
        assert_eq!(search("elephant", None, None).count(), 1);
        assert_eq!(keys.len(), 112);
        // baht coins (was Money) and money exchange (was Commerce) share one category now
        assert_eq!(
            search("บาท", Some(Thailand), Some("Economy & Trade")).count(),
            2
        );
        assert_eq!(
            search("อยุธยา", Some(Thailand), Some("Religion & Culture")).count(),
            1
        );
        assert_eq!(
            search("ပုဂံ", Some(Myanmar), Some("Religion & Culture")).count(),
            1
        );
        assert_eq!(
            search("ดินถล่ม", Some(Thailand), Some("Weather & Disasters")).count(),
            1
        );
        assert!(search("utilities", Some(Myanmar), Some("Energy & Industry")).count() > 2);
        assert_eq!(
            search("ငလျင်", Some(Myanmar), Some("Weather & Disasters")).count(),
            1
        );
    }
}

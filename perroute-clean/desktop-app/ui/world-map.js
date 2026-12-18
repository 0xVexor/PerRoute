// Shared World Map, Flags & Server Display Formatter for PerRoute Desktop UI (classic script)
(() => {
const { GEO_COORDS, GEO_PRESETS } = window.PerRouteGeo;

const COUNTRY_IATA = {
  GB: 'LHR', UK: 'LHR', NL: 'AMS', DE: 'FRA', FR: 'CDG', US: 'NYC',
  AT: 'VIE', PL: 'WAW', FI: 'HEL', TR: 'IST', EE: 'TLL', CH: 'ZRH',
  SE: 'ARN', CA: 'YYZ', JP: 'NRT', SG: 'SIN', AE: 'DXB', AU: 'SYD',
  IT: 'MXP', ES: 'MAD', IR: 'THR', RU: 'MOW',
};

const COUNTRY_COORDS = {
  ...GEO_COORDS,
  IR: [35.69, 51.39],
  GB: [51.51, -0.13],
  UK: [51.51, -0.13],
  NL: [52.37, 4.90],
  DE: [50.11, 8.68],
  FR: [48.86, 2.35],
  US: [39.04, -77.49],
  AT: [48.21, 16.37],
  PL: [52.23, 21.01],
  FI: [60.17, 24.94],
  SE: [59.33, 18.07],
  CH: [47.37, 8.54],
  CA: [43.65, -79.38],
  TR: [41.01, 28.98],
  EE: [59.44, 24.75],
  JP: [35.68, 139.69],
  SG: [1.35, 103.82],
  AE: [25.20, 55.27],
  AU: [-33.87, 151.21],
  IT: [45.46, 9.19],
  ES: [40.42, -3.70],
  RU: [55.75, 37.62],
};

const TZ_ORIGIN_COUNTRY = {
  'Asia/Tehran': 'IR',
  'Europe/Istanbul': 'TR',
  'Asia/Istanbul': 'TR',
  'Asia/Dubai': 'AE',
  'Asia/Baghdad': 'IQ',
  'Asia/Kabul': 'AF',
  'Asia/Baku': 'AZ',
  'Asia/Yerevan': 'AM',
  'Asia/Tbilisi': 'GE',
  'Asia/Riyadh': 'SA',
  'Asia/Qatar': 'QA',
  'Asia/Kuwait': 'KW',
  'Asia/Bahrain': 'BH',
  'Asia/Muscat': 'OM',
  'Asia/Karachi': 'PK',
  'Asia/Kolkata': 'IN',
  'Asia/Calcutta': 'IN',
  'Europe/London': 'GB',
  'Europe/Berlin': 'DE',
  'Europe/Amsterdam': 'NL',
  'Europe/Paris': 'FR',
  'Europe/Warsaw': 'PL',
  'Europe/Rome': 'IT',
  'Europe/Madrid': 'ES',
  'Europe/Vienna': 'AT',
  'Europe/Zurich': 'CH',
  'Europe/Stockholm': 'SE',
  'Europe/Helsinki': 'FI',
  'Europe/Tallinn': 'EE',
  'Europe/Prague': 'CZ',
  'Europe/Bucharest': 'RO',
  'Europe/Sofia': 'BG',
  'Europe/Athens': 'GR',
  'Europe/Brussels': 'BE',
  'Europe/Copenhagen': 'DK',
  'Europe/Oslo': 'NO',
  'Europe/Dublin': 'IE',
  'Europe/Lisbon': 'PT',
  'Europe/Kyiv': 'UA',
  'Europe/Kiev': 'UA',
  'Europe/Moscow': 'RU',
  'America/New_York': 'US',
  'America/Los_Angeles': 'US',
  'America/Chicago': 'US',
  'America/Denver': 'US',
  'America/Toronto': 'CA',
  'America/Vancouver': 'CA',
  'America/Sao_Paulo': 'BR',
  'Asia/Tokyo': 'JP',
  'Asia/Seoul': 'KR',
  'Asia/Singapore': 'SG',
  'Asia/Shanghai': 'CN',
  'Australia/Sydney': 'AU',
};

// Precomputed Chaikin-smoothed hexagonal dot-matrix world coordinates (*10) for 356x178 (2:1)
const WORLD_DOT_COORDS = [1088,100,1136,100,1184,100,1232,100,1280,100,1328,100,1376,100,1424,100,2672,100,2720,100,2768,100,2816,100,2864,100,104,145,152,145,200,145,248,145,296,145,344,145,392,145,440,145,488,145,1112,145,1160,145,1208,145,1256,145,1304,145,1352,145,1880,145,1928,145,2360,145,2408,145,2456,145,2504,145,2552,145,2600,145,2648,145,2696,145,2744,145,2792,145,2840,145,2888,145,2936,145,2984,145,3032,145,3080,145,3128,145,3176,145,3224,145,3272,145,3320,145,80,190,128,190,176,190,224,190,272,190,320,190,368,190,416,190,464,190,512,190,560,190,608,190,656,190,1136,190,1184,190,1232,190,1280,190,1424,190,1472,190,1520,190,1808,190,1856,190,1904,190,2096,190,2144,190,2192,190,2240,190,2288,190,2336,190,2384,190,2432,190,2480,190,2528,190,2576,190,2624,190,2672,190,2720,190,2768,190,2816,190,2864,190,2912,190,2960,190,3008,190,3056,190,3104,190,3152,190,3200,190,3248,190,3296,190,3344,190,3392,190,3440,190,104,235,152,235,200,235,248,235,296,235,344,235,392,235,440,235,488,235,536,235,584,235,632,235,680,235,728,235,776,235,824,235,1208,235,1784,235,1832,235,1880,235,2024,235,2072,235,2120,235,2168,235,2216,235,2264,235,2312,235,2360,235,2408,235,2456,235,2504,235,2552,235,2600,235,2648,235,2696,235,2744,235,2792,235,2840,235,2888,235,2936,235,2984,235,3032,235,3080,235,3128,235,3176,235,3224,235,3272,235,3320,235,3368,235,3416,235,224,280,272,280,320,280,368,280,416,280,464,280,512,280,560,280,608,280,656,280,704,280,752,280,800,280,848,280,896,280,1616,280,1808,280,1856,280,1952,280,2000,280,2048,280,2096,280,2144,280,2192,280,2240,280,2288,280,2336,280,2384,280,2432,280,2480,280,2528,280,2576,280,2624,280,2672,280,2720,280,2768,280,2816,280,2864,280,2912,280,2960,280,3008,280,3056,280,3104,280,3152,280,3200,280,3248,280,3296,280,3344,280,296,325,344,325,392,325,440,325,488,325,536,325,584,325,632,325,680,325,728,325,776,325,824,325,872,325,920,325,968,325,1016,325,1592,325,1640,325,1784,325,1832,325,1880,325,1928,325,1976,325,2024,325,2072,325,2120,325,2168,325,2216,325,2264,325,2312,325,2360,325,2408,325,2456,325,2504,325,2552,325,2600,325,2648,325,2696,325,2744,325,2792,325,2840,325,2888,325,2936,325,2984,325,3032,325,3080,325,3128,325,3176,325,320,370,368,370,416,370,464,370,512,370,560,370,608,370,656,370,704,370,752,370,800,370,848,370,896,370,944,370,992,370,1040,370,1712,370,1760,370,1808,370,1856,370,1904,370,1952,370,2000,370,2048,370,2096,370,2144,370,2192,370,2240,370,2288,370,2336,370,2384,370,2432,370,2480,370,2528,370,2576,370,2624,370,2672,370,2720,370,2768,370,2816,370,2864,370,2912,370,2960,370,3008,370,3056,370,3104,370,3152,370,344,415,392,415,440,415,488,415,536,415,584,415,632,415,680,415,728,415,776,415,824,415,872,415,920,415,968,415,1016,415,1064,415,1640,415,1688,415,1736,415,1784,415,1832,415,1880,415,1928,415,1976,415,2024,415,2072,415,2120,415,2168,415,2216,415,2264,415,2312,415,2360,415,2408,415,2456,415,2504,415,2552,415,2600,415,2648,415,2696,415,2744,415,2792,415,2840,415,2888,415,2936,415,2984,415,3032,415,3080,415,3128,415,368,460,416,460,464,460,512,460,560,460,608,460,656,460,704,460,752,460,800,460,848,460,896,460,944,460,1664,460,1712,460,1760,460,1808,460,1856,460,1904,460,1952,460,2000,460,2048,460,2096,460,2144,460,2192,460,2240,460,2288,460,2336,460,2384,460,2432,460,2480,460,2528,460,2576,460,2624,460,2672,460,2720,460,2768,460,2816,460,2864,460,2912,460,2960,460,3008,460,3056,460,3104,460,3200,460,392,505,440,505,488,505,536,505,584,505,632,505,680,505,728,505,776,505,824,505,872,505,1592,505,1640,505,1832,505,1976,505,2024,505,2072,505,2120,505,2168,505,2216,505,2264,505,2312,505,2360,505,2408,505,2456,505,2504,505,2552,505,2600,505,2648,505,2696,505,2744,505,2792,505,2840,505,2888,505,2936,505,2984,505,3032,505,3176,505,416,550,464,550,512,550,560,550,608,550,656,550,704,550,752,550,800,550,848,550,1712,550,1760,550,2048,550,2096,550,2144,550,2192,550,2240,550,2288,550,2336,550,2384,550,2432,550,2480,550,2528,550,2576,550,2624,550,2672,550,2720,550,2768,550,2816,550,2864,550,2912,550,2960,550,3152,550,440,595,488,595,536,595,584,595,632,595,680,595,728,595,776,595,824,595,1592,595,1640,595,1688,595,1736,595,1784,595,2072,595,2120,595,2168,595,2216,595,2264,595,2312,595,2360,595,2408,595,2456,595,2504,595,2552,595,2600,595,2648,595,2696,595,2744,595,2792,595,2840,595,2888,595,2936,595,464,640,512,640,560,640,608,640,656,640,752,640,800,640,1568,640,1616,640,1664,640,1712,640,1760,640,1808,640,1856,640,1904,640,1952,640,2000,640,2048,640,2096,640,2144,640,2192,640,2240,640,2288,640,2336,640,2384,640,2432,640,2480,640,2528,640,2576,640,2624,640,2672,640,2720,640,2768,640,2816,640,2864,640,2912,640,2960,640,536,685,584,685,1544,685,1592,685,1640,685,1688,685,1736,685,1784,685,1832,685,1880,685,1928,685,1976,685,2024,685,2072,685,2120,685,2168,685,2264,685,2312,685,2360,685,2408,685,2456,685,2504,685,2552,685,2600,685,2648,685,2696,685,2744,685,2792,685,2840,685,2888,685,2936,685,560,730,608,730,1520,730,1568,730,1616,730,1664,730,1712,730,1760,730,1808,730,1856,730,1904,730,1952,730,2000,730,2048,730,2096,730,2144,730,2192,730,2240,730,2432,730,2480,730,2528,730,2576,730,2624,730,2672,730,2720,730,2768,730,2816,730,2864,730,632,775,680,775,728,775,1496,775,1544,775,1592,775,1640,775,1688,775,1736,775,1784,775,1832,775,1880,775,1928,775,1976,775,2024,775,2072,775,2120,775,2168,775,2216,775,2264,775,2456,775,2504,775,2552,775,2696,775,2744,775,2792,775,704,820,752,820,1520,820,1568,820,1616,820,1664,820,1712,820,1760,820,1808,820,1856,820,1904,820,1952,820,2000,820,2048,820,2096,820,2144,820,2192,820,2480,820,2528,820,2720,820,2768,820,2816,820,776,865,920,865,1544,865,1592,865,1640,865,1688,865,1736,865,1784,865,1832,865,1880,865,1928,865,1976,865,2024,865,2072,865,2120,865,2168,865,2504,865,2744,865,2792,865,848,910,896,910,944,910,992,910,1040,910,1568,910,1616,910,1664,910,1712,910,1760,910,1808,910,1856,910,1904,910,1952,910,2000,910,2048,910,2096,910,2144,910,2192,910,2768,910,872,955,920,955,968,955,1016,955,1064,955,1112,955,1784,955,1832,955,1880,955,1928,955,1976,955,2024,955,2072,955,2120,955,2168,955,848,1000,896,1000,944,1000,992,1000,1040,1000,1088,1000,1136,1000,1808,1000,1856,1000,1904,1000,1952,1000,2000,1000,2048,1000,2096,1000,2768,1000,2912,1000,824,1045,872,1045,920,1045,968,1045,1016,1045,1064,1045,1112,1045,1160,1045,1208,1045,1832,1045,1880,1045,1928,1045,1976,1045,2024,1045,2072,1045,3128,1045,848,1090,896,1090,944,1090,992,1090,1040,1090,1088,1090,1136,1090,1184,1090,1232,1090,1280,1090,1808,1090,1856,1090,1904,1090,1952,1090,2000,1090,2048,1090,2096,1090,2864,1090,2912,1090,3200,1090,872,1135,920,1135,968,1135,1016,1135,1064,1135,1112,1135,1160,1135,1208,1135,1256,1135,1832,1135,1880,1135,1928,1135,1976,1135,2024,1135,2072,1135,896,1180,944,1180,992,1180,1040,1180,1088,1180,1136,1180,1184,1180,1232,1180,1808,1180,1856,1180,1904,1180,1952,1180,2000,1180,2048,1180,2192,1180,3056,1180,3104,1180,3152,1180,3200,1180,920,1225,968,1225,1016,1225,1064,1225,1112,1225,1160,1225,1208,1225,1832,1225,1880,1225,1928,1225,1976,1225,2024,1225,2168,1225,2984,1225,3032,1225,3080,1225,3128,1225,3176,1225,3224,1225,944,1270,992,1270,1040,1270,1088,1270,1136,1270,1184,1270,1856,1270,1904,1270,1952,1270,2000,1270,2192,1270,2960,1270,3008,1270,3056,1270,3104,1270,3152,1270,3200,1270,3248,1270,920,1315,968,1315,1016,1315,1064,1315,1112,1315,1160,1315,1832,1315,1880,1315,1928,1315,1976,1315,2024,1315,2936,1315,2984,1315,3032,1315,3080,1315,3128,1315,3176,1315,3224,1315,3272,1315,944,1360,992,1360,1040,1360,1088,1360,1136,1360,1856,1360,1904,1360,1952,1360,2912,1360,2960,1360,3008,1360,3056,1360,3104,1360,3152,1360,3200,1360,3248,1360,3296,1360,920,1405,968,1405,1016,1405,1064,1405,1112,1405,1880,1405,1928,1405,2936,1405,2984,1405,3032,1405,3080,1405,3128,1405,3176,1405,3224,1405,3272,1405,896,1450,944,1450,992,1450,1040,1450,3200,1450,3248,1450,920,1495,968,1495,1016,1495,896,1540,944,1540,872,1585,920,1585,896,1630,944,1630,920,1675];

function buildDotsPathD(r = 1.15) {
  const parts = [];
  const d = (2 * r).toFixed(2);
  for (let i = 0; i < WORLD_DOT_COORDS.length; i += 2) {
    const x = WORLD_DOT_COORDS[i] / 10;
    const y = WORLD_DOT_COORDS[i + 1] / 10;
    parts.push(`M${(x - r).toFixed(1)},${y.toFixed(1)}a${r},${r} 0 1,0 ${d},0a${r},${r} 0 1,0 -${d},0`);
  }
  return parts.join('');
}

function projectCoords(lat, lon) {
  const clampedLon = Math.max(-150, Math.min(170, Number(lon)));
  const clampedLat = Math.max(-56, Math.min(74, Number(lat)));
  const x = ((clampedLon + 150) / 320) * 344 + 6;
  const y = ((74 - clampedLat) / 130) * 162 + 8;
  return [+x.toFixed(1), +y.toFixed(1)];
}

function inferHomeRegionFromNavigator() {
  try {
    const langs = Array.isArray(navigator?.languages) && navigator.languages.length
      ? navigator.languages
      : [navigator?.language];
    for (const raw of langs) {
      const tag = String(raw || '').trim();
      if (!tag) continue;
      const m = tag.match(/[-_]([A-Za-z]{2})\b/);
      if (m) {
        const cc = m[1].toUpperCase();
        if (COUNTRY_COORDS[cc] && !['US', 'GB'].includes(cc)) return cc;
      }
      if (/^fa(?:$|[-_])/i.test(tag)) return 'IR';
    }
  } catch {
    /* ignore */
  }
  return null;
}

function detectOriginLatLon(connected = false, liveGeo = null, originCountry = null, reconnecting = false) {
  try {
    const explicit = String(originCountry || '').trim().toUpperCase();
    if (explicit && COUNTRY_COORDS[explicit] && (!connected || explicit !== liveGeo?.country)) {
      if (!liveGeo || explicit !== liveGeo.country) {
        try { localStorage.setItem('perroute_origin_cc', explicit); } catch {}
      }
      return COUNTRY_COORDS[explicit];
    }

    const navCc = inferHomeRegionFromNavigator();
    if (navCc && COUNTRY_COORDS[navCc] && (!connected || navCc !== liveGeo?.country)) {
      return COUNTRY_COORDS[navCc];
    }

    const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
    const spoofedTz = liveGeo?.timezone;
    const tzCc = TZ_ORIGIN_COUNTRY[tz]
      || Object.values(GEO_PRESETS).find((p) => p.timezone === tz)?.country;

    const saved = (() => { try { return localStorage.getItem('perroute_origin_cc'); } catch { return null; } })();
    if (saved && COUNTRY_COORDS[saved] && (!connected || saved !== liveGeo?.country)) {
      return COUNTRY_COORDS[saved];
    }

    if (!reconnecting && tz && tz !== spoofedTz && tzCc && COUNTRY_COORDS[tzCc] && tzCc !== liveGeo?.country) {
      if (!connected && !liveGeo) {
        try { localStorage.setItem('perroute_origin_cc', tzCc); } catch {}
      }
      return COUNTRY_COORDS[tzCc];
    }
    if (!reconnecting && tzCc && COUNTRY_COORDS[tzCc] && tzCc !== liveGeo?.country) {
      return COUNTRY_COORDS[tzCc];
    }
  } catch {
    /* ignore */
  }
  return COUNTRY_COORDS.IR;
}

function leadingCountryCode(name) {
  const str = String(name || '');
  const m = str.match(/([\u{1F1E6}-\u{1F1FF}])([\u{1F1E6}-\u{1F1FF}])/u);
  if (m) {
    const a = String.fromCharCode(m[1].codePointAt(0) - 0x1f1e6 + 65);
    const b = String.fromCharCode(m[2].codePointAt(0) - 0x1f1e6 + 65);
    return a + b;
  }
  return null;
}

function flagForCountry(cc) {
  const code = String(cc || '').toUpperCase();
  const normalized = code === 'UK' ? 'GB' : code;
  if (!/^[A-Z]{2}$/.test(normalized)) return '';
  return String.fromCodePoint(...[...normalized].map((c) => 0x1f1e6 + c.charCodeAt(0) - 65));
}

function leadingFlag(name, fallbackCountry) {
  const m = String(name || '').match(/([\u{1F1E6}-\u{1F1FF}]{2})/u);
  if (m) return m[1];
  return flagForCountry(fallbackCountry);
}

function stripLeadingFlag(name) {
  return String(name || '')
    .replace(/^[\u{1F1E6}-\u{1F1FF}]{2}\s*/gu, '')
    .replace(/\s*[\u{1F1E6}-\u{1F1FF}]{2}$/gu, '')
    .trim();
}

function formatDuration(ms) {
  const sec = Math.max(0, Math.floor(ms / 1000));
  const h = String(Math.floor(sec / 3600)).padStart(2, '0');
  const m = String(Math.floor((sec % 3600) / 60)).padStart(2, '0');
  const s = String(sec % 60).padStart(2, '0');
  return `${h}:${m}:${s}`;
}

function populateWorldMapSvg(svgEl) {
  if (!svgEl) return;
  const dotsD = buildDotsPathD(1.15);
  svgEl.innerHTML = `<defs>
    <path id="worldDotsShape" d="${dotsD}"/>
    <radialGradient id="mapVigGrad" cx="50%" cy="50%" r="58%">
      <stop offset="56%" stop-color="white" stop-opacity="1"/>
      <stop offset="100%" stop-color="white" stop-opacity="0.16"/>
    </radialGradient>
    <mask id="mapVigMask"><rect width="356" height="178" fill="url(#mapVigGrad)"/></mask>
    <radialGradient id="destDotGrad" gradientUnits="userSpaceOnUse" cx="167" cy="36" r="46">
      <stop offset="0%" stop-color="white" stop-opacity="0.95"/>
      <stop offset="55%" stop-color="white" stop-opacity="0.4"/>
      <stop offset="100%" stop-color="white" stop-opacity="0"/>
    </radialGradient>
    <mask id="destDotMask"><rect width="356" height="178" fill="url(#destDotGrad)"/></mask>
    <radialGradient id="destSpotlightGrad" cx="50%" cy="50%" r="50%">
      <stop offset="0%" stop-color="#d8ff54" stop-opacity="0.18"/>
      <stop offset="65%" stop-color="#d8ff54" stop-opacity="0.04"/>
      <stop offset="100%" stop-color="#d8ff54" stop-opacity="0"/>
    </radialGradient>
    <filter id="routeNeon" x="-40%" y="-40%" width="180%" height="180%">
      <feGaussianBlur stdDeviation="2" result="blur"/>
      <feMerge><feMergeNode in="blur"/><feMergeNode in="SourceGraphic"/></feMerge>
    </filter>
  </defs>
  <use href="#worldDotsShape" fill="rgba(245, 246, 243, 0.22)" mask="url(#mapVigMask)"/>
  <use data-map="lit-dots" href="#worldDotsShape" fill="var(--lime)" mask="url(#destDotMask)" opacity="0"/>
  <circle data-map="spotlight" cx="167" cy="36" r="48" fill="url(#destSpotlightGrad)" opacity="0"/>
  <path data-map="glow" d="M222.8 55.7 Q195 16 167 36" stroke="var(--lime)" stroke-width="5" stroke-linecap="round" fill="none" opacity="0"/>
  <path data-map="route" class="route" pathLength="1" d="M222.8 55.7 Q195 16 167 36" stroke="var(--lime)" stroke-width="2" stroke-linecap="round" fill="none" vector-effect="non-scaling-stroke" filter="url(#routeNeon)" opacity="0"/>
  <circle data-map="packet" class="route-packet" r="2.1" fill="#ffffff" filter="url(#routeNeon)" opacity="0">
    <animateMotion data-map="packet-motion" dur="2.2s" repeatCount="indefinite" path="M222.8 55.7 Q195 16 167 36"/>
  </circle>
  <circle data-map="origin-ring" cx="222.8" cy="55.7" r="3.5" fill="none" stroke="rgba(245,246,243,0.34)" stroke-width="0.6"/>
  <circle data-map="origin-dot" cx="222.8" cy="55.7" r="2.2" fill="#f5f6f3" stroke="#0b0c0f" stroke-width="0.8"/>
  <text data-map="origin-label" x="222.8" y="65" text-anchor="middle" class="you-tag">YOU</text>
  <circle data-map="radar-1" class="radar radar-a" cx="167" cy="36" r="3.4" fill="none" stroke="var(--lime)" stroke-width="0.85" opacity="0"/>
  <circle data-map="radar-2" class="radar radar-b" cx="167" cy="36" r="3.4" fill="none" stroke="var(--lime)" stroke-width="0.7" opacity="0"/>
  <circle data-map="dest-dot" cx="167" cy="36" r="2.2" fill="var(--lime)" stroke="#0b0c0f" stroke-width="0.8" opacity="0"/>`;
  if (typeof ResizeObserver === 'function' && !svgEl.__mapResizeObserver) {
    svgEl.__mapResizeObserver = new ResizeObserver(() => {
      if (svgEl.__lastMapArgs) {
        updateHeroWorldMap(svgEl.__lastMapArgs);
      }
    });
    svgEl.__mapResizeObserver.observe(svgEl);
  }
}

function updateHeroWorldMap(args) {
  const {
    heroEl,
    svgEl,
    destTagEl,
    connected,
    reconnecting,
    hasError = false,
    destCountry,
    originCountry = null,
    liveGeo,
    prevKeyRef,
  } = args || {};
  if (!heroEl || !svgEl) return;
  svgEl.__lastMapArgs = args;
  const litDots = svgEl.querySelector('[data-map="lit-dots"]');
  const dotGrad = svgEl.querySelector('#destDotGrad');
  const spotlight = svgEl.querySelector('[data-map="spotlight"]');
  const routeGlow = svgEl.querySelector('[data-map="glow"]');
  const routePath = svgEl.querySelector('[data-map="route"]');
  const packet = svgEl.querySelector('[data-map="packet"]');
  const packetMotion = svgEl.querySelector('[data-map="packet-motion"]');
  const originRing = svgEl.querySelector('[data-map="origin-ring"]');
  const originDot = svgEl.querySelector('[data-map="origin-dot"]');
  const originLabel = svgEl.querySelector('[data-map="origin-label"]');
  const radar1 = svgEl.querySelector('[data-map="radar-1"]');
  const radar2 = svgEl.querySelector('[data-map="radar-2"]');
  const destDot = svgEl.querySelector('[data-map="dest-dot"]');

  const [oLat, oLon] = detectOriginLatLon(connected, liveGeo, originCountry, reconnecting);
  const [ox, oy] = projectCoords(oLat, oLon);

  let dLatLon = COUNTRY_COORDS.DE;
  if (connected && typeof liveGeo?.latitude === 'number' && typeof liveGeo?.longitude === 'number') {
    dLatLon = [liveGeo.latitude, liveGeo.longitude];
  } else if (destCountry && COUNTRY_COORDS[destCountry]) {
    dLatLon = COUNTRY_COORDS[destCountry];
  } else if (!destCountry) {
    dLatLon = COUNTRY_COORDS.GB;
  }
  const [dx, dy] = projectCoords(dLatLon[0], dLatLon[1]);

  const sRect = typeof svgEl.getBoundingClientRect === 'function' ? svgEl.getBoundingClientRect() : null;
  const hasRect = Boolean(sRect && sRect.width > 0 && sRect.height > 0);
  const scale = hasRect ? (Math.min(sRect.width / 356, sRect.height / 178) || 1) : 1;
  const compact = hasRect ? sRect.width < 480 : false;
  const dotScreenR = compact ? 3.1 : 3.8;
  const dotSvgR = hasRect ? +(dotScreenR / scale).toFixed(2) : 2.2;
  const dotStrokeW = hasRect ? +(1.15 / scale).toFixed(2) : 0.8;
  const ringSvgR = hasRect ? +((dotScreenR * 1.45) / scale).toFixed(2) : 3.5;
  const ringStrokeW = hasRect ? +(0.7 / scale).toFixed(2) : 0.6;
  const radarSvgR = hasRect ? +((dotScreenR * 1.35) / scale).toFixed(2) : 3.4;
  const packetSvgR = hasRect ? +((compact ? 2.1 : 2.5) / scale).toFixed(2) : 2.1;
  const labelScreenPx = compact ? 10 : 11.5;
  const labelSvgPx = hasRect ? +(labelScreenPx / scale).toFixed(2) : 5.5;
  const labelStrokeW = hasRect ? +(2.5 / scale).toFixed(2) : 1.4;
  const labelOffsetY = hasRect ? +((dotScreenR + 12) / scale).toFixed(2) : 9.5;

  originRing.setAttribute('cx', ox);
  originRing.setAttribute('cy', oy);
  originRing.setAttribute('r', ringSvgR);
  originRing.setAttribute('stroke-width', ringStrokeW);
  originDot.setAttribute('cx', ox);
  originDot.setAttribute('cy', oy);
  originDot.setAttribute('r', dotSvgR);
  originDot.setAttribute('stroke-width', dotStrokeW);
  originLabel.setAttribute('x', ox);
  originLabel.setAttribute('y', Math.min(172, +(oy + labelOffsetY).toFixed(2)));
  originLabel.style.fontSize = `${labelSvgPx}px`;
  originLabel.style.strokeWidth = `${labelStrokeW}px`;

  if (dotGrad) {
    dotGrad.setAttribute('cx', dx);
    dotGrad.setAttribute('cy', dy);
  }
  spotlight.setAttribute('cx', dx);
  spotlight.setAttribute('cy', dy);
  radar1.setAttribute('cx', dx);
  radar1.setAttribute('cy', dy);
  radar1.setAttribute('r', radarSvgR);
  radar1.setAttribute('stroke-width', +(1.0 / scale).toFixed(2));
  radar2.setAttribute('cx', dx);
  radar2.setAttribute('cy', dy);
  radar2.setAttribute('r', radarSvgR);
  radar2.setAttribute('stroke-width', +(0.85 / scale).toFixed(2));
  destDot.setAttribute('cx', dx);
  destDot.setAttribute('cy', dy);
  destDot.setAttribute('r', dotSvgR);
  destDot.setAttribute('stroke-width', dotStrokeW);
  packet.setAttribute('r', packetSvgR);

  const mx = +((ox + dx) / 2).toFixed(1);
  const dist = Math.hypot(dx - ox, dy - oy);
  const lift = Math.max(14, Math.min(40, dist * 0.34));
  const cy = +Math.max(10, Math.min(oy, dy) - lift).toFixed(1);
  const dAttr = `M${ox} ${oy} Q${mx} ${cy} ${dx} ${dy}`;

  routeGlow.setAttribute('d', dAttr);
  routePath.setAttribute('d', dAttr);
  packetMotion.setAttribute('path', dAttr);

  const strokeColor = hasError ? 'var(--coral)' : 'var(--lime)';
  if (litDots) litDots.setAttribute('fill', strokeColor);
  routeGlow.setAttribute('stroke', strokeColor);
  routePath.setAttribute('stroke', strokeColor);
  radar1.setAttribute('stroke', strokeColor);
  radar2.setAttribute('stroke', strokeColor);
  destDot.setAttribute('fill', strokeColor);

  const activeVisual = Boolean(connected || reconnecting || hasError);
  heroEl.classList.toggle('connected', Boolean(connected));
  heroEl.classList.toggle('retry', Boolean(reconnecting));
  heroEl.classList.toggle('is-err', Boolean(hasError));

  if (litDots) litDots.setAttribute('opacity', connected ? '0.95' : (activeVisual ? '0.4' : '0'));
  spotlight.setAttribute('opacity', connected ? '1' : '0');
  routeGlow.setAttribute('opacity', connected ? '0.2' : '0');
  routePath.setAttribute('opacity', activeVisual ? '1' : '0');
  packet.setAttribute('opacity', connected ? '0.95' : '0');
  radar1.setAttribute('opacity', connected ? '0.65' : '0');
  radar2.setAttribute('opacity', connected ? '0.45' : '0');
  destDot.setAttribute('opacity', activeVisual ? '1' : '0.4');

  const routeKey = `${activeVisual}:${ox},${oy}->${dx},${dy}`;
  if (activeVisual && prevKeyRef && routeKey !== prevKeyRef.value) {
    prevKeyRef.value = routeKey;
    routePath.classList.remove('route');
    void routePath.getBoundingClientRect();
    routePath.classList.add('route');
    try {
      packetMotion.beginElement?.();
    } catch {
      /* ignore */
    }
  } else if (!activeVisual && prevKeyRef) {
    prevKeyRef.value = '';
  }

  if (destTagEl) {
    const iata = (destCountry ? (COUNTRY_IATA[destCountry] || destCountry) : 'NODE');
    destTagEl.textContent = iata;
    destTagEl.classList.toggle('hidden', !activeVisual);
    destTagEl.classList.toggle('is-err', Boolean(hasError));
    if (activeVisual) {
      const parentEl = destTagEl.offsetParent || heroEl;
      const pRect = parentEl.getBoundingClientRect();
      const sRect = svgEl.getBoundingClientRect();
      if (pRect.width > 0 && sRect.width > 0) {
        const scale = Math.min(sRect.width / 356, sRect.height / 178);
        const offX = (sRect.width - 356 * scale) / 2;
        const offY = (sRect.height - 178 * scale) / 2;
        const px = (sRect.left - pRect.left) + offX + dx * scale;
        const py = (sRect.top - pRect.top) + offY + dy * scale;
        const leftPct = Math.max(6, Math.min(82, ((px + 10) / pRect.width) * 100));
        const topPct = Math.max(10, Math.min(78, ((py - 11) / pRect.height) * 100));
        destTagEl.style.left = `${leftPct.toFixed(1)}%`;
        destTagEl.style.top = `${topPct.toFixed(1)}%`;
      } else {
        destTagEl.style.left = `${Math.max(8, Math.min(80, (dx / 356) * 100 + 2)).toFixed(1)}%`;
        destTagEl.style.top = `${Math.max(12, Math.min(76, (dy / 178) * 100)).toFixed(1)}%`;
      }
    }
  }
}

function makeSignalSvg(muted = false) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '2.1');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', muted ? 'lucide sig-muted' : 'lucide lucide-signal');
  svg.innerHTML = '<path d="M2 20h.01"/><path d="M7 20v-4"/><path d="M12 20v-8"/><path d="M17 20V8"/><path d="M22 4v16"/>';
  return svg;
}

function makeGlobeSvg() {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.9');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', 'lucide');
  svg.innerHTML = '<circle cx="12" cy="12" r="10"/><line x1="2" y1="12" x2="22" y2="12"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/>';
  return svg;
}

function makeStarSvg(filled) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', filled ? 'var(--lime)' : 'none');
  svg.setAttribute('stroke', filled ? 'var(--lime)' : 'currentColor');
  svg.setAttribute('stroke-width', '2');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', 'lucide');
  svg.innerHTML = '<polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>';
  return svg;
}

function makeCheckCircleSvg() {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '2.4');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', 'lucide');
  svg.innerHTML = '<polyline points="20 6 9 17 4 12"/>';
  return svg;
}

const EXTRA_COUNTRY_META = {
  UK: { country: 'United Kingdom', city: 'London' },
  EE: { country: 'Estonia', city: 'Tallinn' },
  PL: { country: 'Poland', city: 'Warsaw' },
  AT: { country: 'Austria', city: 'Vienna' },
  IT: { country: 'Italy', city: 'Milan' },
  ES: { country: 'Spain', city: 'Madrid' },
  RO: { country: 'Romania', city: 'Bucharest' },
  BG: { country: 'Bulgaria', city: 'Sofia' },
  CZ: { country: 'Czechia', city: 'Prague' },
  NO: { country: 'Norway', city: 'Oslo' },
  DK: { country: 'Denmark', city: 'Copenhagen' },
  IE: { country: 'Ireland', city: 'Dublin' },
  HK: { country: 'Hong Kong', city: '' },
  KR: { country: 'South Korea', city: 'Seoul' },
  RU: { country: 'Russia', city: 'Moscow' },
  IN: { country: 'India', city: 'Mumbai' },
  BR: { country: 'Brazil', city: 'Sao Paulo' },
  UA: { country: 'Ukraine', city: 'Kyiv' },
  MD: { country: 'Moldova', city: 'Chisinau' },
  LV: { country: 'Latvia', city: 'Riga' },
  LT: { country: 'Lithuania', city: 'Vilnius' },
  HU: { country: 'Hungary', city: 'Budapest' },
  GR: { country: 'Greece', city: 'Athens' },
  PT: { country: 'Portugal', city: 'Lisbon' },
  BE: { country: 'Belgium', city: 'Brussels' },
};

const REGION_HINTS = [
  ['CH', /\b(?:zurich|zrh|swiss|switzerland|geneva)\b/i],
  ['DE', /\b(?:germany|frankfurt|fra|berlin|munich|falkenstein|nuremberg|hetzner)\b/i],
  ['GB', /\b(?:uk|united\s*kingdom|england|britain|london|lhr|manchester)\b/i],
  ['NL', /\b(?:netherlands|holland|amsterdam|ams|rotterdam)\b/i],
  ['FR', /\b(?:france|paris|cdg|marseille|strasbourg)\b/i],
  ['US', /\b(?:usa|united\s*states|america|new\s*york|nyc|ashburn|los\s*angeles|dallas|miami|seattle|chicago|silicon|san\s*jose)\b/i],
  ['FI', /\b(?:finland|helsinki|hel)\b/i],
  ['SE', /\b(?:sweden|stockholm|arn)\b/i],
  ['CA', /\b(?:canada|toronto|yyz|montreal|vancouver)\b/i],
  ['TR', /\b(?:turkey|turkiye|istanbul|ist|ankara)\b/i],
  ['AE', /\b(?:uae|dubai|dxb|emirates|abu\s*dhabi)\b/i],
  ['JP', /\b(?:japan|tokyo|nrt|osaka)\b/i],
  ['SG', /\b(?:singapore|sin)\b/i],
  ['EE', /\b(?:estonia|tallinn|tll)\b/i],
  ['PL', /\b(?:poland|warsaw|waw)\b/i],
  ['AT', /\b(?:austria|vienna|vie)\b/i],
  ['IT', /\b(?:italy|milan|rome|mxp)\b/i],
  ['ES', /\b(?:spain|madrid|barcelona)\b/i],
  ['IR', /\b(?:iran|tehran|thr)\b/i],
];

let regionDisplay = null;
function resolveCountryName(cc) {
  const code = String(cc || '').toUpperCase();
  if (!code) return '';
  if (EXTRA_COUNTRY_META[code]) return EXTRA_COUNTRY_META[code];
  const preset = GEO_PRESETS[code];
  if (preset?.label) {
    const m = preset.label.match(/^(.+?)\s*\(([^)]+)\)$/);
    if (m) {
      const country = m[1].trim();
      const rawCity = m[2].trim();
      const city = code === 'US' && rawCity === 'East' ? 'New York' : rawCity;
      return { country, city };
    }
    return { country: preset.label, city: '' };
  }
  try {
    if (!regionDisplay && typeof Intl?.DisplayNames === 'function') {
      regionDisplay = new Intl.DisplayNames(['en'], { type: 'region' });
    }
    const name = regionDisplay?.of(code === 'UK' ? 'GB' : code);
    if (name && name !== code) return { country: name, city: '' };
  } catch {
    /* ignore */
  }
  return { country: code, city: '' };
}

function detectServerCountry(server) {
  const fromFlag = leadingCountryCode(server?.name);
  if (fromFlag) return fromFlag === 'UK' ? 'GB' : fromFlag;
  const name = String(server?.name || '').trim();
  const prefixMatch = name.match(/^([a-z]{2})(?:[-_:\s]+|$)/i);
  if (prefixMatch) {
    const cc = prefixMatch[1].toUpperCase() === 'UK' ? 'GB' : prefixMatch[1].toUpperCase();
    if (COUNTRY_COORDS[cc]) return cc;
  }
  const hay = `${name} ${server?.server || ''}`;
  for (const [cc, rx] of REGION_HINTS) {
    if (rx.test(hay)) return cc;
  }
  return null;
}

function formatProtocolShort(proto) {
  const p = String(proto || 'proxy').toLowerCase();
  if (p === 'shadowsocks') return 'SS';
  if (p === 'wireguard') return 'WG';
  if (p === 'hysteria2' || p === 'hysteria') return 'HY2';
  if (p === 'socks5' || p === 'socks5h' || p === 'socks') return 'SOCKS';
  return p.toUpperCase();
}

function formatServerDisplay(server, allServers = []) {
  const cc = detectServerCountry(server);
  const flag = cc ? flagForCountry(cc) : '';
  const proto = formatProtocolShort(server?.protocol);
  const meta = cc ? resolveCountryName(cc) : null;

  const list = Array.isArray(allServers) && allServers.length > 0 ? allServers : [server];
  const groupKey = cc || 'OTHER';
  const groupMatches = list.filter((item) => (detectServerCountry(item) || 'OTHER') === groupKey);
  const idxInGroup = groupMatches.findIndex((item) => item?.id && item.id === server?.id);
  const nodeNum = idxInGroup >= 0 ? idxInGroup + 1 : 1;
  const showNodeNum = groupMatches.length > 1 || !cc;

  if (meta?.country) {
    const subParts = [];
    if (meta.city) subParts.push(meta.city);
    subParts.push(proto);
    if (showNodeNum) subParts.push(`#${nodeNum}`);
    return {
      countryCode: cc,
      flag,
      title: meta.country,
      subtitle: subParts.join(' · '),
    };
  }

  const host = String(server?.server || 'Unknown').trim();
  const title = showNodeNum ? `Relay Node #${nodeNum}` : 'Relay Node';
  return {
    countryCode: null,
    flag: '',
    title,
    subtitle: host ? `${host} · ${proto}` : proto,
  };
}

const SVG_FLAGS = {
  DE: '<rect width="32" height="11" fill="#18181b"/><rect y="11" width="32" height="10" fill="#dc2626"/><rect y="21" width="32" height="11" fill="#facc15"/>',
  CH: '<rect width="32" height="32" fill="#d52b1e"/><rect x="13" y="6" width="6" height="20" rx="1" fill="#fff"/><rect x="6" y="13" width="20" height="6" rx="1" fill="#fff"/>',
  GB: '<rect width="32" height="32" fill="#012169"/><path d="M0 0L32 32M32 0L0 32" stroke="#fff" stroke-width="5.5"/><path d="M0 0L32 32M32 0L0 32" stroke="#c8102e" stroke-width="2.6"/><path d="M16 0V32M0 16H32" stroke="#fff" stroke-width="9"/><path d="M16 0V32M0 16H32" stroke="#c8102e" stroke-width="5"/>',
  US: '<rect width="32" height="32" fill="#fff"/><g fill="#b22234"><rect width="32" height="2.6"/><rect y="5.2" width="32" height="2.6"/><rect y="10.4" width="32" height="2.6"/><rect y="15.6" width="32" height="2.6"/><rect y="20.8" width="32" height="2.6"/><rect y="26" width="32" height="2.6"/><rect y="30" width="32" height="2"/></g><rect width="15" height="17" fill="#3c3b6e"/><g fill="#fff" opacity="0.92"><circle cx="3.5" cy="3.5" r="1"/><circle cx="7.5" cy="3.5" r="1"/><circle cx="11.5" cy="3.5" r="1"/><circle cx="5.5" cy="6.5" r="1"/><circle cx="9.5" cy="6.5" r="1"/><circle cx="3.5" cy="9.5" r="1"/><circle cx="7.5" cy="9.5" r="1"/><circle cx="11.5" cy="9.5" r="1"/><circle cx="5.5" cy="12.5" r="1"/><circle cx="9.5" cy="12.5" r="1"/></g>',
  NL: '<rect width="32" height="11" fill="#ae1c28"/><rect y="11" width="32" height="10" fill="#fff"/><rect y="21" width="32" height="11" fill="#21468b"/>',
  FR: '<rect width="11" height="32" fill="#0055a4"/><rect x="11" width="10" height="32" fill="#fff"/><rect x="21" width="11" height="32" fill="#ef4135"/>',
  FI: '<rect width="32" height="32" fill="#fff"/><rect x="9" width="6" height="32" fill="#003580"/><rect y="13" width="32" height="6" fill="#003580"/>',
  SE: '<rect width="32" height="32" fill="#006aa7"/><rect x="9" width="6" height="32" fill="#fecc02"/><rect y="13" width="32" height="6" fill="#fecc02"/>',
  CA: '<rect width="8" height="32" fill="#d80621"/><rect x="8" width="16" height="32" fill="#fff"/><rect x="24" width="8" height="32" fill="#d80621"/><path d="M16 7l1.8 4.4 3-.8-.8 3 3.2 1.6-2.4 1.8.6 1.8H17v3.6h-2v-3.6h-4.4l.6-1.8-2.4-1.8 3.2-1.6-.8-3 3 .8z" fill="#d80621"/>',
  JP: '<rect width="32" height="32" fill="#fff"/><circle cx="16" cy="16" r="7.5" fill="#bc002d"/>',
  SG: '<rect width="32" height="16" fill="#ef3340"/><rect y="16" width="32" height="16" fill="#fff"/><circle cx="10.5" cy="8" r="4.8" fill="#fff"/><circle cx="12.2" cy="8" r="4.1" fill="#ef3340"/><g fill="#fff"><circle cx="14.5" cy="5.5" r=".9"/><circle cx="17" cy="7.5" r=".9"/><circle cx="16" cy="10.2" r=".9"/><circle cx="13" cy="10.2" r=".9"/><circle cx="12" cy="7.5" r=".9"/></g>',
  TR: '<rect width="32" height="32" fill="#e30a17"/><circle cx="13" cy="16" r="6.8" fill="#fff"/><circle cx="14.8" cy="16" r="5.4" fill="#e30a17"/><polygon points="21.5,12.5 22.4,15 25,15 22.9,16.6 23.7,19.1 21.5,17.6 19.3,19.1 20.1,16.6 18,15 20.6,15" fill="#fff"/>',
  AE: '<rect x="9" width="23" height="11" fill="#00732f"/><rect x="9" y="11" width="23" height="10" fill="#fff"/><rect x="9" y="21" width="23" height="11" fill="#18181b"/><rect width="9" height="32" fill="#e11d2a"/>',
  AT: '<rect width="32" height="11" fill="#ed2939"/><rect y="11" width="32" height="10" fill="#fff"/><rect y="21" width="32" height="11" fill="#ed2939"/>',
  PL: '<rect width="32" height="16" fill="#fff"/><rect y="16" width="32" height="16" fill="#dc143c"/>',
  UA: '<rect width="32" height="16" fill="#0057b7"/><rect y="16" width="32" height="16" fill="#ffd700"/>',
  EE: '<rect width="32" height="11" fill="#0072ce"/><rect y="11" width="32" height="10" fill="#18181b"/><rect y="21" width="32" height="11" fill="#fff"/>',
  RU: '<rect width="32" height="11" fill="#fff"/><rect y="11" width="32" height="10" fill="#0039a6"/><rect y="21" width="32" height="11" fill="#d52b1e"/>',
  IT: '<rect width="11" height="32" fill="#009246"/><rect x="11" width="10" height="32" fill="#fff"/><rect x="21" width="11" height="32" fill="#ce2b37"/>',
  ES: '<rect width="32" height="8" fill="#aa151b"/><rect y="8" width="32" height="16" fill="#f1bf00"/><rect y="24" width="32" height="8" fill="#aa151b"/>',
  IE: '<rect width="11" height="32" fill="#169b62"/><rect x="11" width="10" height="32" fill="#fff"/><rect x="21" width="11" height="32" fill="#ff883e"/>',
  BE: '<rect width="11" height="32" fill="#18181b"/><rect x="11" width="10" height="32" fill="#fae042"/><rect x="21" width="11" height="32" fill="#ed2939"/>',
  RO: '<rect width="11" height="32" fill="#002b7f"/><rect x="11" width="10" height="32" fill="#fcd116"/><rect x="21" width="11" height="32" fill="#ce1126"/>',
  BG: '<rect width="32" height="11" fill="#fff"/><rect y="11" width="32" height="10" fill="#00966e"/><rect y="21" width="32" height="11" fill="#d62612"/>',
  HU: '<rect width="32" height="11" fill="#ce2939"/><rect y="11" width="32" height="10" fill="#fff"/><rect y="21" width="32" height="11" fill="#477050"/>',
  LV: '<rect width="32" height="13" fill="#9e3039"/><rect y="13" width="32" height="6" fill="#fff"/><rect y="19" width="32" height="13" fill="#9e3039"/>',
  LT: '<rect width="32" height="11" fill="#fdb913"/><rect y="11" width="32" height="10" fill="#006a44"/><rect y="21" width="32" height="11" fill="#c1272d"/>',
  DK: '<rect width="32" height="32" fill="#c60c30"/><rect x="9" width="5" height="32" fill="#fff"/><rect y="13.5" width="32" height="5" fill="#fff"/>',
  NO: '<rect width="32" height="32" fill="#ba0c2f"/><rect x="8.5" width="7" height="32" fill="#fff"/><rect y="12.5" width="32" height="7" fill="#fff"/><rect x="10" width="4" height="32" fill="#00205b"/><rect y="14" width="32" height="4" fill="#00205b"/>',
  IR: '<rect width="32" height="11" fill="#239f40"/><rect y="11" width="32" height="10" fill="#fff"/><rect y="21" width="32" height="11" fill="#da0000"/>',
  IN: '<rect width="32" height="11" fill="#ff9933"/><rect y="11" width="32" height="10" fill="#fff"/><rect y="21" width="32" height="11" fill="#138808"/><circle cx="16" cy="16" r="3.4" fill="none" stroke="#000080" stroke-width="1.2"/>',
  HK: '<rect width="32" height="32" fill="#de2910"/><g fill="#fff"><circle cx="16" cy="10.5" r="2.2"/><circle cx="21" cy="14" r="2.2"/><circle cx="19" cy="20" r="2.2"/><circle cx="13" cy="20" r="2.2"/><circle cx="11" cy="14" r="2.2"/></g>',
  KR: '<rect width="32" height="32" fill="#fff"/><path d="M16 9a7 7 0 0 1 0 14 3.5 3.5 0 0 1 0-7 3.5 3.5 0 0 0 0-7z" fill="#cd2e3a"/><path d="M16 23a7 7 0 0 1 0-14 3.5 3.5 0 0 0 0 7 3.5 3.5 0 0 1 0 7z" fill="#0047a0"/>',
  CZ: '<rect width="32" height="16" fill="#fff"/><rect y="16" width="32" height="16" fill="#d7141a"/><polygon points="0,0 16,16 0,32" fill="#11457e"/>',
  BR: '<rect width="32" height="32" fill="#009c3b"/><polygon points="16,4 29,16 16,28 3,16" fill="#ffdf00"/><circle cx="16" cy="16" r="5.5" fill="#002776"/>',
  AU: '<rect width="32" height="32" fill="#012169"/><rect width="15" height="15" fill="#012169"/><path d="M0 0L15 15M15 0L0 15" stroke="#fff" stroke-width="2.5"/><path d="M7.5 0V15M0 7.5H15" stroke="#fff" stroke-width="4"/><path d="M7.5 0V15M0 7.5H15" stroke="#c8102e" stroke-width="2.2"/><g fill="#fff"><circle cx="23" cy="9" r="1.4"/><circle cx="25" cy="17" r="1.4"/><circle cx="20" cy="22" r="1.6"/><circle cx="9" cy="23" r="1.8"/></g>',
  GR: '<rect width="32" height="32" fill="#0d5eaf"/><g fill="#fff"><rect y="3.5" width="32" height="3.5"/><rect y="10.5" width="32" height="3.5"/><rect y="17.5" width="32" height="3.5"/><rect y="24.5" width="32" height="3.5"/></g><rect width="14" height="14" fill="#0d5eaf"/><rect x="5.5" width="3" height="14" fill="#fff"/><rect y="5.5" width="14" height="3" fill="#fff"/>',
  PT: '<rect width="13" height="32" fill="#006600"/><rect x="13" width="19" height="32" fill="#ff0000"/><circle cx="13" cy="16" r="4.5" fill="#ff0"/><circle cx="13" cy="16" r="3" fill="#fff" stroke="#039" stroke-width="1"/>',
};

function makeFlagSvg(ccOrFlag) {
  let code = String(ccOrFlag || '').trim().toUpperCase();
  if (!/^[A-Z]{2}$/.test(code)) {
    const extracted = leadingCountryCode(ccOrFlag);
    code = extracted || '';
  }
  if (code === 'UK') code = 'GB';

  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 32 32');
  svg.setAttribute('preserveAspectRatio', 'xMidYMid slice');
  svg.setAttribute('aria-hidden', 'true');

  if (code && SVG_FLAGS[code]) {
    svg.innerHTML = SVG_FLAGS[code];
    return svg;
  }

  if (/^[A-Z]{2}$/.test(code)) {
    svg.innerHTML = `<rect width="32" height="32" fill="#131924"/>
      <circle cx="16" cy="16" r="11.5" fill="none" stroke="rgba(216,255,84,0.18)" stroke-width="1"/>
      <path d="M4.5 16h23M16 4.5v23" stroke="rgba(255,255,255,0.08)" stroke-width="1"/>
      <text x="16" y="20" text-anchor="middle" fill="#f5f6f3" font-family="ui-monospace, Menlo, monospace" font-size="11" font-weight="700" letter-spacing="0.06em">${code}</text>`;
    return svg;
  }

  svg.innerHTML = `<rect width="32" height="32" fill="#121815"/>
    <circle cx="16" cy="16" r="11" fill="rgba(216,255,84,0.09)" stroke="rgba(216,255,84,0.45)" stroke-width="1.2"/>
    <ellipse cx="16" cy="16" rx="5.4" ry="11" fill="none" stroke="rgba(216,255,84,0.34)" stroke-width="1"/>
    <line x1="5" y1="16" x2="27" y2="16" stroke="rgba(216,255,84,0.34)" stroke-width="1"/>
    <circle cx="16" cy="16" r="2.3" fill="#d8ff54"/>`;
  return svg;
}

function makeTrashSvg() {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.9');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', 'lucide');
  svg.innerHTML = '<polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>';
  return svg;
}

  window.PerRouteMap = {
    COUNTRY_IATA,
    COUNTRY_COORDS,
    populateWorldMapSvg,
    updateHeroWorldMap,
    detectServerCountry,
    formatProtocolShort,
    formatServerDisplay,
    makeFlagSvg,
    makeTrashSvg,
    leadingCountryCode,
    flagForCountry,
    stripLeadingFlag,
  };
})();

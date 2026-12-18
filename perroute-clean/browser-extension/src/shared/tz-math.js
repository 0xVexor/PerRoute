// Pure IANA timezone math, locale/header sanitizers, and geographic presets shared across
// background controller, UI, content shield verification, and unit tests.

const WEEKDAY_NAMES = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTH_NAMES = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

// Verified global country presets: [code, timezone, locale, label, lat, lon]
const COUNTRY_PRESET_ROWS = [
  ["US", "America/New_York", "en-US", "United States (East)", 40.71, -74.01],
  ["US-WEST", "America/Los_Angeles", "en-US", "United States (West)", 37.34, -121.89],
  ["DE", "Europe/Berlin", "de-DE", "Germany (Frankfurt)", 52.5, 13.37],
  ["NL", "Europe/Amsterdam", "nl-NL", "Netherlands (Amsterdam)", 52.37, 4.9],
  ["GB", "Europe/London", "en-GB", "United Kingdom (London)", 51.51, -0.13],
  ["FR", "Europe/Paris", "fr-FR", "France (Paris)", 48.87, 2.33],
  ["FI", "Europe/Helsinki", "fi-FI", "Finland (Helsinki)", 60.17, 24.97],
  ["SE", "Europe/Stockholm", "sv-SE", "Sweden (Stockholm)", 59.33, 18.05],
  ["CH", "Europe/Zurich", "de-CH", "Switzerland (Zurich)", 47.38, 8.53],
  ["CA", "America/Toronto", "en-CA", "Canada (Toronto)", 43.65, -79.38],
  ["JP", "Asia/Tokyo", "ja-JP", "Japan (Tokyo)", 35.65, 139.74],
  ["SG", "Asia/Singapore", "en-SG", "Singapore", 1.28, 103.85],
  ["TR", "Europe/Istanbul", "tr-TR", "Turkey (Istanbul)", 41.02, 28.97],
  ["AE", "Asia/Dubai", "ar-AE", "UAE (Dubai)", 25.3, 55.3],
  ["AF", "Asia/Kabul", "fa-AF", "Afghanistan", 34.52, 69.2],
  ["AX", "Europe/Mariehamn", "sv-AX", "\u00c5land Islands", 60.1, 19.95],
  ["AL", "Europe/Tirane", "sq-AL", "Albania", 41.33, 19.83],
  ["DZ", "Africa/Algiers", "ar-DZ", "Algeria", 36.78, 3.05],
  ["AD", "Europe/Andorra", "ca-AD", "Andorra", 42.5, 1.52],
  ["AO", "Africa/Luanda", "pt-AO", "Angola", -8.8, 13.23],
  ["AI", "America/Anguilla", "en-AI", "Anguilla", 18.2, -63.07],
  ["AQ", "Antarctica/McMurdo", "en-AQ", "Antarctica", -77.83, 166.6],
  ["AG", "America/Antigua", "en-AG", "Antigua & Barbuda", 17.05, -61.8],
  ["AR", "America/Argentina/Buenos_Aires", "es-AR", "Argentina", -34.6, -58.45],
  ["AM", "Asia/Yerevan", "hy-AM", "Armenia", 40.18, 44.5],
  ["AW", "America/Aruba", "nl-AW", "Aruba", 12.5, -69.97],
  ["AU", "Australia/Sydney", "en-AU", "Australia", -33.87, 151.22],
  ["AT", "Europe/Vienna", "de-AT", "Austria", 48.22, 16.33],
  ["AZ", "Asia/Baku", "az-AZ", "Azerbaijan", 40.38, 49.85],
  ["BS", "America/Nassau", "en-BS", "Bahamas", 25.08, -77.35],
  ["BH", "Asia/Bahrain", "ar-BH", "Bahrain", 26.38, 50.58],
  ["BD", "Asia/Dhaka", "bn-BD", "Bangladesh", 23.72, 90.42],
  ["BB", "America/Barbados", "en-BB", "Barbados", 13.1, -59.62],
  ["BY", "Europe/Minsk", "ru-BY", "Belarus", 53.9, 27.57],
  ["BE", "Europe/Brussels", "nl-BE", "Belgium", 50.83, 4.33],
  ["BZ", "America/Belize", "en-BZ", "Belize", 17.5, -88.2],
  ["BJ", "Africa/Porto-Novo", "fr-BJ", "Benin", 6.48, 2.62],
  ["BM", "Atlantic/Bermuda", "en-BM", "Bermuda", 32.28, -64.77],
  ["BT", "Asia/Thimphu", "dz-BT", "Bhutan", 27.47, 89.65],
  ["BO", "America/La_Paz", "es-BO", "Bolivia", -16.5, -68.15],
  ["BA", "Europe/Sarajevo", "bs-BA", "Bosnia & Herzegovina", 43.87, 18.42],
  ["BW", "Africa/Gaborone", "en-BW", "Botswana", -24.65, 25.92],
  ["BR", "America/Sao_Paulo", "pt-BR", "Brazil", -23.53, -46.62],
  ["IO", "Indian/Chagos", "en-IO", "British Indian Ocean Territory", -7.33, 72.42],
  ["BN", "Asia/Brunei", "ms-BN", "Brunei", 4.93, 114.92],
  ["BG", "Europe/Sofia", "bg-BG", "Bulgaria", 42.68, 23.32],
  ["BF", "Africa/Ouagadougou", "fr-BF", "Burkina Faso", 12.37, -1.52],
  ["BI", "Africa/Bujumbura", "rn-BI", "Burundi", -3.38, 29.37],
  ["KH", "Asia/Phnom_Penh", "km-KH", "Cambodia", 11.55, 104.92],
  ["CM", "Africa/Douala", "fr-CM", "Cameroon", 4.05, 9.7],
  ["CV", "Atlantic/Cape_Verde", "pt-CV", "Cape Verde", 14.92, -23.52],
  ["BQ", "America/Kralendijk", "pap-BQ", "Caribbean NL", 12.15, -68.28],
  ["KY", "America/Cayman", "en-KY", "Cayman Islands", 19.3, -81.38],
  ["CF", "Africa/Bangui", "sg-CF", "Central African Rep.", 4.37, 18.58],
  ["TD", "Africa/Ndjamena", "ar-TD", "Chad", 12.12, 15.05],
  ["CL", "America/Santiago", "es-CL", "Chile", -33.45, -70.67],
  ["CN", "Asia/Shanghai", "zh-CN", "China", 31.23, 121.47],
  ["CX", "Indian/Christmas", "en-CX", "Christmas Island", -10.42, 105.72],
  ["CC", "Indian/Cocos", "ms-CC", "Cocos (Keeling) Islands", -12.17, 96.92],
  ["CO", "America/Bogota", "es-CO", "Colombia", 4.6, -74.08],
  ["KM", "Indian/Comoro", "ar-KM", "Comoros", -11.68, 43.27],
  ["CD", "Africa/Kinshasa", "fr-CD", "Congo (Dem. Rep.)", -4.3, 15.3],
  ["CG", "Africa/Brazzaville", "fr-CG", "Congo (Rep.)", -4.27, 15.28],
  ["CK", "Pacific/Rarotonga", "en-CK", "Cook Islands", -21.23, -159.77],
  ["CR", "America/Costa_Rica", "es-CR", "Costa Rica", 9.93, -84.08],
  ["CI", "Africa/Abidjan", "fr-CI", "C\u00f4te d\u2019Ivoire", 5.32, -4.03],
  ["HR", "Europe/Zagreb", "hr-HR", "Croatia", 45.8, 15.97],
  ["CU", "America/Havana", "es-CU", "Cuba", 23.13, -82.37],
  ["CW", "America/Curacao", "pap-CW", "Cura\u00e7ao", 12.18, -69],
  ["CY", "Asia/Nicosia", "el-CY", "Cyprus", 35.17, 33.37],
  ["CZ", "Europe/Prague", "cs-CZ", "Czech Republic", 50.08, 14.43],
  ["DK", "Europe/Copenhagen", "da-DK", "Denmark", 55.67, 12.58],
  ["DJ", "Africa/Djibouti", "fr-DJ", "Djibouti", 11.6, 43.15],
  ["DM", "America/Dominica", "en-DM", "Dominica", 15.3, -61.4],
  ["DO", "America/Santo_Domingo", "es-DO", "Dominican Republic", 18.47, -69.9],
  ["TL", "Asia/Dili", "pt-TL", "East Timor", -8.55, 125.58],
  ["EC", "America/Guayaquil", "es-EC", "Ecuador", -2.17, -79.83],
  ["EG", "Africa/Cairo", "ar-EG", "Egypt", 30.05, 31.25],
  ["SV", "America/El_Salvador", "es-SV", "El Salvador", 13.7, -89.2],
  ["GQ", "Africa/Malabo", "es-GQ", "Equatorial Guinea", 3.75, 8.78],
  ["ER", "Africa/Asmara", "ti-ER", "Eritrea", 15.33, 38.88],
  ["EE", "Europe/Tallinn", "et-EE", "Estonia", 59.42, 24.75],
  ["SZ", "Africa/Mbabane", "en-SZ", "Eswatini (Swaziland)", -26.3, 31.1],
  ["ET", "Africa/Addis_Ababa", "am-ET", "Ethiopia", 9.03, 38.7],
  ["FK", "Atlantic/Stanley", "en-FK", "Falkland Islands", -51.7, -57.85],
  ["FO", "Atlantic/Faroe", "fo-FO", "Faroe Islands", 62.02, -6.77],
  ["FJ", "Pacific/Fiji", "en-FJ", "Fiji", -18.13, 178.42],
  ["GF", "America/Cayenne", "fr-GF", "French Guiana", 4.93, -52.33],
  ["PF", "Pacific/Tahiti", "fr-PF", "French Polynesia", -17.53, -149.57],
  ["TF", "Indian/Kerguelen", "fr-TF", "French S. Terr.", -49.35, 70.22],
  ["GA", "Africa/Libreville", "fr-GA", "Gabon", 0.38, 9.45],
  ["GM", "Africa/Banjul", "en-GM", "Gambia", 13.47, -16.65],
  ["GE", "Asia/Tbilisi", "ka-GE", "Georgia", 41.72, 44.82],
  ["GH", "Africa/Accra", "ak-GH", "Ghana", 5.55, -0.22],
  ["GI", "Europe/Gibraltar", "en-GI", "Gibraltar", 36.13, -5.35],
  ["GR", "Europe/Athens", "el-GR", "Greece", 37.97, 23.72],
  ["GL", "America/Nuuk", "kl-GL", "Greenland", 64.18, -51.73],
  ["GD", "America/Grenada", "en-GD", "Grenada", 12.05, -61.75],
  ["GP", "America/Guadeloupe", "fr-GP", "Guadeloupe", 16.23, -61.53],
  ["GU", "Pacific/Guam", "en-GU", "Guam", 13.47, 144.75],
  ["GT", "America/Guatemala", "es-GT", "Guatemala", 14.63, -90.52],
  ["GG", "Europe/Guernsey", "en-GG", "Guernsey", 49.45, -2.54],
  ["GN", "Africa/Conakry", "fr-GN", "Guinea", 9.52, -13.72],
  ["GW", "Africa/Bissau", "pt-GW", "Guinea-Bissau", 11.85, -15.58],
  ["GY", "America/Guyana", "en-GY", "Guyana", 6.8, -58.17],
  ["HT", "America/Port-au-Prince", "ht-HT", "Haiti", 18.53, -72.33],
  ["HN", "America/Tegucigalpa", "es-HN", "Honduras", 14.1, -87.22],
  ["HK", "Asia/Hong_Kong", "zh-HK", "Hong Kong", 22.28, 114.15],
  ["HU", "Europe/Budapest", "hu-HU", "Hungary", 47.5, 19.08],
  ["IS", "Atlantic/Reykjavik", "is-IS", "Iceland", 64.15, -21.85],
  ["IN", "Asia/Kolkata", "en-IN", "India", 22.53, 88.37],
  ["ID", "Asia/Jakarta", "id-ID", "Indonesia", -6.17, 106.8],
  ["IR", "Asia/Tehran", "fa-IR", "Iran", 35.67, 51.43],
  ["IQ", "Asia/Baghdad", "ar-IQ", "Iraq", 33.35, 44.42],
  ["IE", "Europe/Dublin", "en-IE", "Ireland", 53.33, -6.25],
  ["IM", "Europe/Isle_of_Man", "en-IM", "Isle of Man", 54.15, -4.47],
  ["IL", "Asia/Jerusalem", "he-IL", "Israel", 31.78, 35.22],
  ["IT", "Europe/Rome", "it-IT", "Italy", 41.9, 12.48],
  ["JM", "America/Jamaica", "en-JM", "Jamaica", 17.97, -76.79],
  ["JE", "Europe/Jersey", "en-JE", "Jersey", 49.18, -2.11],
  ["JO", "Asia/Amman", "ar-JO", "Jordan", 31.95, 35.93],
  ["KZ", "Asia/Almaty", "ru-KZ", "Kazakhstan", 43.25, 76.95],
  ["KE", "Africa/Nairobi", "sw-KE", "Kenya", -1.28, 36.82],
  ["KI", "Pacific/Tarawa", "en-KI", "Kiribati", 1.42, 173],
  ["KP", "Asia/Pyongyang", "ko-KP", "Korea (North)", 39.02, 125.75],
  ["KR", "Asia/Seoul", "ko-KR", "Korea (South)", 37.55, 126.97],
  ["KW", "Asia/Kuwait", "ar-KW", "Kuwait", 29.33, 47.98],
  ["KG", "Asia/Bishkek", "ky-KG", "Kyrgyzstan", 42.9, 74.6],
  ["LA", "Asia/Vientiane", "lo-LA", "Laos", 17.97, 102.6],
  ["LV", "Europe/Riga", "lv-LV", "Latvia", 56.95, 24.1],
  ["LB", "Asia/Beirut", "ar-LB", "Lebanon", 33.88, 35.5],
  ["LS", "Africa/Maseru", "st-LS", "Lesotho", -29.47, 27.5],
  ["LR", "Africa/Monrovia", "en-LR", "Liberia", 6.3, -10.78],
  ["LY", "Africa/Tripoli", "ar-LY", "Libya", 32.9, 13.18],
  ["LI", "Europe/Vaduz", "de-LI", "Liechtenstein", 47.15, 9.52],
  ["LT", "Europe/Vilnius", "lt-LT", "Lithuania", 54.68, 25.32],
  ["LU", "Europe/Luxembourg", "fr-LU", "Luxembourg", 49.6, 6.15],
  ["MO", "Asia/Macau", "zh-MO", "Macau", 22.2, 113.54],
  ["MG", "Indian/Antananarivo", "mg-MG", "Madagascar", -18.92, 47.52],
  ["MW", "Africa/Blantyre", "en-MW", "Malawi", -15.78, 35],
  ["MY", "Asia/Kuala_Lumpur", "ms-MY", "Malaysia", 3.17, 101.7],
  ["MV", "Indian/Maldives", "dv-MV", "Maldives", 4.17, 73.5],
  ["ML", "Africa/Bamako", "bm-ML", "Mali", 12.65, -8],
  ["MT", "Europe/Malta", "mt-MT", "Malta", 35.9, 14.52],
  ["MH", "Pacific/Majuro", "en-MH", "Marshall Islands", 7.15, 171.2],
  ["MQ", "America/Martinique", "fr-MQ", "Martinique", 14.6, -61.08],
  ["MR", "Africa/Nouakchott", "ar-MR", "Mauritania", 18.1, -15.95],
  ["MU", "Indian/Mauritius", "fr-MU", "Mauritius", -20.17, 57.5],
  ["YT", "Indian/Mayotte", "fr-YT", "Mayotte", -12.78, 45.23],
  ["MX", "America/Mexico_City", "es-MX", "Mexico", 19.4, -99.15],
  ["FM", "Pacific/Chuuk", "en-FM", "Micronesia", 7.42, 151.78],
  ["MD", "Europe/Chisinau", "ro-MD", "Moldova", 47, 28.83],
  ["MC", "Europe/Monaco", "fr-MC", "Monaco", 43.7, 7.38],
  ["MN", "Asia/Ulaanbaatar", "mn-MN", "Mongolia", 47.92, 106.88],
  ["ME", "Europe/Podgorica", "sr-ME", "Montenegro", 42.43, 19.27],
  ["MS", "America/Montserrat", "en-MS", "Montserrat", 16.72, -62.22],
  ["MA", "Africa/Casablanca", "ar-MA", "Morocco", 33.65, -7.58],
  ["MZ", "Africa/Maputo", "pt-MZ", "Mozambique", -25.97, 32.58],
  ["MM", "Asia/Yangon", "my-MM", "Myanmar (Burma)", 16.78, 96.17],
  ["NA", "Africa/Windhoek", "af-NA", "Namibia", -22.57, 17.1],
  ["NR", "Pacific/Nauru", "en-NR", "Nauru", -0.52, 166.92],
  ["NP", "Asia/Kathmandu", "ne-NP", "Nepal", 27.72, 85.32],
  ["NC", "Pacific/Noumea", "fr-NC", "New Caledonia", -22.27, 166.45],
  ["NZ", "Pacific/Auckland", "en-NZ", "New Zealand", -36.87, 174.77],
  ["NI", "America/Managua", "es-NI", "Nicaragua", 12.15, -86.28],
  ["NE", "Africa/Niamey", "ha-NE", "Niger", 13.52, 2.12],
  ["NG", "Africa/Lagos", "en-NG", "Nigeria", 6.45, 3.4],
  ["NU", "Pacific/Niue", "en-NU", "Niue", -19.02, -169.92],
  ["NF", "Pacific/Norfolk", "en-NF", "Norfolk Island", -29.05, 167.97],
  ["MK", "Europe/Skopje", "mk-MK", "North Macedonia", 41.98, 21.43],
  ["MP", "Pacific/Saipan", "en-MP", "Northern Mariana Islands", 15.2, 145.75],
  ["NO", "Europe/Oslo", "nb-NO", "Norway", 59.92, 10.75],
  ["OM", "Asia/Muscat", "ar-OM", "Oman", 23.6, 58.58],
  ["PK", "Asia/Karachi", "ur-PK", "Pakistan", 24.87, 67.05],
  ["PW", "Pacific/Palau", "pau-PW", "Palau", 7.33, 134.48],
  ["PS", "Asia/Gaza", "ar-PS", "Palestine", 31.5, 34.47],
  ["PA", "America/Panama", "es-PA", "Panama", 8.97, -79.53],
  ["PG", "Pacific/Port_Moresby", "tpi-PG", "Papua New Guinea", -9.5, 147.17],
  ["PY", "America/Asuncion", "gn-PY", "Paraguay", -25.27, -57.67],
  ["PE", "America/Lima", "es-PE", "Peru", -12.05, -77.05],
  ["PH", "Asia/Manila", "fil-PH", "Philippines", 14.59, 120.97],
  ["PN", "Pacific/Pitcairn", "en-PN", "Pitcairn", -25.07, -130.08],
  ["PL", "Europe/Warsaw", "pl-PL", "Poland", 52.25, 21],
  ["PT", "Europe/Lisbon", "pt-PT", "Portugal", 38.72, -9.13],
  ["PR", "America/Puerto_Rico", "es-PR", "Puerto Rico", 18.47, -66.11],
  ["QA", "Asia/Qatar", "ar-QA", "Qatar", 25.28, 51.53],
  ["RE", "Indian/Reunion", "fr-RE", "R\u00e9union", -20.87, 55.47],
  ["RO", "Europe/Bucharest", "ro-RO", "Romania", 44.43, 26.1],
  ["RU", "Europe/Moscow", "ru-RU", "Russia", 55.76, 37.62],
  ["RW", "Africa/Kigali", "rw-RW", "Rwanda", -1.95, 30.07],
  ["AS", "Pacific/Pago_Pago", "sm-AS", "Samoa (American)", -14.27, -170.7],
  ["WS", "Pacific/Apia", "sm-WS", "Samoa (western)", -13.83, -171.73],
  ["SM", "Europe/San_Marino", "it-SM", "San Marino", 43.92, 12.47],
  ["ST", "Africa/Sao_Tome", "pt-ST", "Sao Tome & Principe", 0.33, 6.73],
  ["SA", "Asia/Riyadh", "ar-SA", "Saudi Arabia", 24.63, 46.72],
  ["SN", "Africa/Dakar", "wo-SN", "Senegal", 14.67, -17.43],
  ["RS", "Europe/Belgrade", "sr-RS", "Serbia", 44.83, 20.5],
  ["SC", "Indian/Mahe", "fr-SC", "Seychelles", -4.67, 55.47],
  ["SL", "Africa/Freetown", "en-SL", "Sierra Leone", 8.5, -13.25],
  ["SK", "Europe/Bratislava", "sk-SK", "Slovakia", 48.15, 17.12],
  ["SI", "Europe/Ljubljana", "sl-SI", "Slovenia", 46.05, 14.52],
  ["SB", "Pacific/Guadalcanal", "en-SB", "Solomon Islands", -9.53, 160.2],
  ["SO", "Africa/Mogadishu", "so-SO", "Somalia", 2.07, 45.37],
  ["ZA", "Africa/Johannesburg", "en-ZA", "South Africa", -26.25, 28],
  ["GS", "Atlantic/South_Georgia", "en-GS", "South Georgia & the South Sandwich Islands", -54.27, -36.53],
  ["SS", "Africa/Juba", "ar-SS", "South Sudan", 4.85, 31.62],
  ["ES", "Europe/Madrid", "es-ES", "Spain", 40.4, -3.68],
  ["LK", "Asia/Colombo", "si-LK", "Sri Lanka", 6.93, 79.85],
  ["BL", "America/St_Barthelemy", "fr-BL", "St Barthelemy", 17.88, -62.85],
  ["SH", "Atlantic/St_Helena", "en-SH", "St Helena", -15.92, -5.7],
  ["KN", "America/St_Kitts", "en-KN", "St Kitts & Nevis", 17.3, -62.72],
  ["LC", "America/St_Lucia", "en-LC", "St Lucia", 14.02, -61],
  ["SX", "America/Lower_Princes", "en-SX", "St Maarten (Dutch)", 18.05, -63.05],
  ["MF", "America/Marigot", "fr-MF", "St Martin (French)", 18.07, -63.08],
  ["PM", "America/Miquelon", "fr-PM", "St Pierre & Miquelon", 47.05, -56.33],
  ["VC", "America/St_Vincent", "en-VC", "St Vincent", 13.15, -61.23],
  ["SD", "Africa/Khartoum", "ar-SD", "Sudan", 15.6, 32.53],
  ["SR", "America/Paramaribo", "nl-SR", "Suriname", 5.83, -55.17],
  ["SJ", "Arctic/Longyearbyen", "nb-SJ", "Svalbard & Jan Mayen", 78, 16],
  ["SY", "Asia/Damascus", "ar-SY", "Syria", 33.5, 36.3],
  ["TW", "Asia/Taipei", "zh-TW", "Taiwan", 25.05, 121.5],
  ["TJ", "Asia/Dushanbe", "tg-TJ", "Tajikistan", 38.58, 68.8],
  ["TZ", "Africa/Dar_es_Salaam", "sw-TZ", "Tanzania", -6.8, 39.28],
  ["TH", "Asia/Bangkok", "th-TH", "Thailand", 13.75, 100.52],
  ["TG", "Africa/Lome", "fr-TG", "Togo", 6.13, 1.22],
  ["TK", "Pacific/Fakaofo", "tkl-TK", "Tokelau", -9.37, -171.23],
  ["TO", "Pacific/Tongatapu", "to-TO", "Tonga", -21.13, -175.2],
  ["TT", "America/Port_of_Spain", "en-TT", "Trinidad & Tobago", 10.65, -61.52],
  ["TN", "Africa/Tunis", "ar-TN", "Tunisia", 36.8, 10.18],
  ["TM", "Asia/Ashgabat", "tk-TM", "Turkmenistan", 37.95, 58.38],
  ["TC", "America/Grand_Turk", "en-TC", "Turks & Caicos Is", 21.47, -71.13],
  ["TV", "Pacific/Funafuti", "tvl-TV", "Tuvalu", -8.52, 179.22],
  ["UG", "Africa/Kampala", "sw-UG", "Uganda", 0.32, 32.42],
  ["UA", "Europe/Kyiv", "uk-UA", "Ukraine", 50.43, 30.52],
  ["UY", "America/Montevideo", "es-UY", "Uruguay", -34.91, -56.21],
  ["UM", "Pacific/Midway", "en-UM", "US minor outlying islands", 28.22, -177.37],
  ["UZ", "Asia/Samarkand", "uz-UZ", "Uzbekistan", 39.67, 66.8],
  ["VU", "Pacific/Efate", "bi-VU", "Vanuatu", -17.67, 168.42],
  ["VA", "Europe/Vatican", "it-VA", "Vatican City", 41.9, 12.45],
  ["VE", "America/Caracas", "es-VE", "Venezuela", 10.5, -66.93],
  ["VN", "Asia/Ho_Chi_Minh", "vi-VN", "Vietnam", 10.75, 106.67],
  ["VG", "America/Tortola", "en-VG", "Virgin Islands (UK)", 18.45, -64.62],
  ["VI", "America/St_Thomas", "en-VI", "Virgin Islands (US)", 18.35, -64.93],
  ["WF", "Pacific/Wallis", "fr-WF", "Wallis & Futuna", -13.3, -176.17],
  ["EH", "Africa/El_Aaiun", "ar-EH", "Western Sahara", 27.15, -13.2],
  ["YE", "Asia/Aden", "ar-YE", "Yemen", 12.75, 45.2],
  ["ZM", "Africa/Lusaka", "en-ZM", "Zambia", -15.42, 28.28],
  ["ZW", "Africa/Harare", "sn-ZW", "Zimbabwe", -17.83, 31.05],
];

function defaultAcceptLanguageFor(locale) {
  const base = String(locale || 'en-US').split('-')[0].toLowerCase();
  return base === 'en' ? `${locale},en;q=0.9` : `${locale},${base};q=0.9,en-US;q=0.8,en;q=0.7`;
}

const presetsMap = {};
const coordsMap = {};
for (const [code, timezone, locale, label, lat, lon] of COUNTRY_PRESET_ROWS) {
  const country = code === 'US-WEST' ? 'US' : code;
  presetsMap[code] = Object.freeze({
    country,
    timezone,
    locale,
    acceptLanguage: defaultAcceptLanguageFor(locale),
    label,
  });
  if (code !== 'US-WEST') coordsMap[code] = [lat, lon];
}

export const GEO_PRESETS = Object.freeze(presetsMap);
export const GEO_COORDS = Object.freeze(coordsMap);

export function presetForCountry(code) {
  const key = typeof code === 'string' ? code.trim().toUpperCase() : '';
  return GEO_PRESETS[key] || {
    country: key || 'US',
    timezone: 'UTC',
    locale: 'en-US',
    acceptLanguage: 'en-US,en;q=0.9',
    label: key || 'UTC Safe Default',
  };
}

export function sanitizeTimezone(raw, DateTimeFormatCtor = Intl.DateTimeFormat) {
  if (typeof raw !== 'string') return 'UTC';
  const s = raw.trim();
  if (!s || s.length > 64 || s.startsWith('/') || s.endsWith('/') || s.includes('..') || !/^[A-Za-z0-9_/+-]+$/.test(s)) {
    return 'UTC';
  }
  try {
    new DateTimeFormatCtor('en-US', { timeZone: s });
    return s;
  } catch {
    return 'UTC';
  }
}

export function sanitizeLocale(raw) {
  if (typeof raw !== 'string') return 'en-US';
  const s = raw.trim();
  if (!/^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8}){0,3}$/.test(s)) return 'en-US';
  return s;
}

export function sanitizeAcceptLanguage(raw, fallbackLocale = 'en-US') {
  const loc = sanitizeLocale(fallbackLocale);
  if (typeof raw !== 'string') return `${loc},en;q=0.9`;
  const s = raw.trim();
  if (!s || s.length > 96 || !/^[A-Za-z0-9,;=. -]+$/.test(s)) return `${loc},en;q=0.9`;
  return s;
}

export function languagesFor(locale) {
  const clean = sanitizeLocale(locale);
  const base = clean.split('-')[0].toLowerCase();
  const list = base && base !== clean.toLowerCase() ? [clean, base] : [clean];
  return Object.freeze(list);
}

export function localDateParts(utcMs, timeZone, DateTimeFormatCtor = Intl.DateTimeFormat) {
  const fmt = new DateTimeFormatCtor('en-US', {
    timeZone,
    year: 'numeric',
    month: 'numeric',
    day: 'numeric',
    hour: 'numeric',
    minute: 'numeric',
    second: 'numeric',
    hourCycle: 'h23',
  });
  const map = {};
  for (const p of fmt.formatToParts(utcMs)) {
    if (p.type !== 'literal') map[p.type] = Number(p.value);
  }
  const year = map.year ?? 1970;
  const month0 = (map.month ?? 1) - 1;
  const day = map.day ?? 1;
  const hour = (map.hour ?? 0) % 24;
  const minute = map.minute ?? 0;
  const second = map.second ?? 0;
  const msMod = ((utcMs % 1000) + 1000) % 1000;
  const wallUtc = Date.UTC(year, month0, day, hour, minute, second);
  const weekday = new Date(wallUtc).getUTCDay();
  return {
    year,
    month0,
    day,
    weekday,
    weekdayName: WEEKDAY_NAMES[weekday],
    monthName: MONTH_NAMES[month0] ?? 'Jan',
    hour,
    minute,
    second,
    millisecond: msMod,
  };
}

/** Matches Date.prototype.getTimezoneOffset() (UTC - local in minutes). */
export function timezoneOffsetMinutes(utcMs, timeZone, DateTimeFormatCtor = Intl.DateTimeFormat) {
  if (!Number.isFinite(utcMs)) return Number.NaN;
  const p = localDateParts(utcMs, timeZone, DateTimeFormatCtor);
  const wallUtc = Date.UTC(p.year, p.month0, p.day, p.hour, p.minute, p.second);
  const utcFloorSec = utcMs - (((utcMs % 1000) + 1000) % 1000);
  const diffMin = Math.round((wallUtc - utcFloorSec) / 60_000);
  return diffMin === 0 ? 0 : -diffMin;
}

export function wallTimeToUtcMs(
  year,
  month0,
  day,
  hour,
  minute,
  second,
  millisecond,
  timeZone,
  DateTimeFormatCtor = Intl.DateTimeFormat,
) {
  const wallUtc = Date.UTC(year, month0, day, hour, minute, second, millisecond);
  if (!Number.isFinite(wallUtc)) return Number.NaN;
  const firstOffset = timezoneOffsetMinutes(wallUtc, timeZone, DateTimeFormatCtor);
  const guess = wallUtc + firstOffset * 60_000;
  const secondOffset = timezoneOffsetMinutes(guess, timeZone, DateTimeFormatCtor);
  return wallUtc + secondOffset * 60_000;
}

export function formatGmtOffset(offsetMinutes) {
  const eastMinutes = -offsetMinutes;
  const sign = eastMinutes >= 0 ? '+' : '-';
  const abs = Math.abs(Math.round(offsetMinutes));
  const hh = String(Math.floor(abs / 60)).padStart(2, '0');
  const mm = String(abs % 60).padStart(2, '0');
  return `GMT${sign}${hh}${mm}`;
}

export function longTimeZoneName(utcMs, timeZone, DateTimeFormatCtor = Intl.DateTimeFormat) {
  try {
    const parts = new DateTimeFormatCtor('en-US', { timeZone, timeZoneName: 'long' }).formatToParts(utcMs);
    return parts.find((p) => p.type === 'timeZoneName')?.value ?? timeZone;
  } catch {
    return timeZone;
  }
}

export function formatV8DateParts(utcMs, timeZone, DateTimeFormatCtor = Intl.DateTimeFormat) {
  const p = localDateParts(utcMs, timeZone, DateTimeFormatCtor);
  const offset = timezoneOffsetMinutes(utcMs, timeZone, DateTimeFormatCtor);
  const dd = String(p.day).padStart(2, '0');
  const yyyy = p.year < 0 ? `-${String(Math.abs(p.year)).padStart(4, '0')}` : String(p.year).padStart(4, '0');
  const hh = String(p.hour).padStart(2, '0');
  const mm = String(p.minute).padStart(2, '0');
  const ss = String(p.second).padStart(2, '0');
  return {
    datePart: `${p.weekdayName} ${p.monthName} ${dd} ${yyyy}`,
    timePart: `${hh}:${mm}:${ss} ${formatGmtOffset(offset)} (${longTimeZoneName(utcMs, timeZone, DateTimeFormatCtor)})`,
  };
}

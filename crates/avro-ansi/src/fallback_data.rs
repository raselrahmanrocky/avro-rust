//! The embedded fallback ANSI encoding definition (R-D63).
//!
//! This is the ANSI V2 (Bijoy Modern / SutonnyMJ) JSON definition, carried in
//! the binary only so the Default fallback row works on a clean install.
//! It is fallback data, not a discovered file: the mapping folders are still
//! scanned at runtime and any file there is used instead of this table.
//! The same document is expected as assets/ansi_mappings/V2 (Bijoy Modern).json
//! on the owner's machine; this copy is never listed as a menu row by itself.

pub(crate) const FALLBACK_ENCODING_JSON: &str = r####"
{
    "Metadata": {
        "Encoding": "ANSI V2 (Bijoy Modern)",
        "Type": "ANSI Encoding",
        "Version": "2.1",
        "Company": "Ananda Computers",
        "Developer": "Mustafa Jabbar",
        "Modified By": "Md Rasel Rahman Rocky & Sherlock",
        "Suggested Font": "SutonnyMJ, SamakalMJ, JugantorMJ"
    },
    "Constants": {
        "Numbers": {
            "A_0": {
                "UnicodeKey": "#$09E6",
                "Value": "#$0030",
                "Comment": "০"
            },
            "A_1": {
                "UnicodeKey": "#$09E7",
                "Value": "#$0031",
                "Comment": "১"
            },
            "A_2": {
                "UnicodeKey": "#$09E8",
                "Value": "#$0032",
                "Comment": "২"
            },
            "A_3": {
                "UnicodeKey": "#$09E9",
                "Value": "#$0033",
                "Comment": "৩"
            },
            "A_4": {
                "UnicodeKey": "#$09EA",
                "Value": "#$0034",
                "Comment": "৪"
            },
            "A_5": {
                "UnicodeKey": "#$09EB",
                "Value": "#$0035",
                "Comment": "৫"
            },
            "A_6": {
                "UnicodeKey": "#$09EC",
                "Value": "#$0036",
                "Comment": "৬"
            },
            "A_7": {
                "UnicodeKey": "#$09ED",
                "Value": "#$0037",
                "Comment": "৭"
            },
            "A_8": {
                "UnicodeKey": "#$09EE",
                "Value": "#$0038",
                "Comment": "৮"
            },
            "A_9": {
                "UnicodeKey": "#$09EF",
                "Value": "#$0039",
                "Comment": "৯"
            }
        },
        "VowelsAndKars": {
            "A_A": {
                "UnicodeKey": "#$0985",
                "Value": "#$0041",
                "Comment": "অ"
            },
            "A_AA": {
                "UnicodeKey": "#$0986",
                "Value": "#$0041#$0076",
                "Comment": "আ"
            },
            "A_AAKar": {
                "UnicodeKey": "#$09BE",
                "Value": "#$0076",
                "Comment": "া (আ-কার)"
            },
            "A_I": {
                "UnicodeKey": "#$0987",
                "Value": "#$0042",
                "Comment": "ই"
            },
            "A_IKar": {
                "UnicodeKey": "#$09BF",
                "Value": "#$0077",
                "Comment": "ি (ই-কার)"
            },
            "A_II": {
                "UnicodeKey": "#$0988",
                "Value": "#$0043",
                "Comment": "ঈ"
            },
            "A_IIKar": {
                "UnicodeKey": "#$09C0",
                "Value": "#$0078",
                "Comment": "ী (ঈ-কার)"
            },
            "A_U": {
                "UnicodeKey": "#$0989",
                "Value": "#$0044",
                "Comment": "উ"
            },
            "A_UKar2": {
                "UnicodeKey": "#$09C1",
                "Value": "#$0079",
                "Comment": "ু (উ-কার ২ - ঝুলন্ত)"
            },
            "A_UKar1": {
                "UnicodeKey": "#$09C1",
                "Value": "#$007A",
                "Comment": "ু (উ-কার ১ - সাধারণ)"
            },
            "A_UKar3": {
                "UnicodeKey": "#$09C1",
                "Value": "#$2013",
                "Comment": "ু (উ-কার ৩ - ড়ু/ঢ়ু)"
            },
            "A_UKar4": {
                "UnicodeKey": "#$09C1",
                "Value": "#$00E6",
                "Comment": "ু (উ-কার ৪ - রু)"
            },
            "A_UU": {
                "UnicodeKey": "#$098A",
                "Value": "#$0045",
                "Comment": "ঊ"
            },
            "A_UUKar2": {
                "UnicodeKey": "#$09C2",
                "Value": "#$007E",
                "Comment": "ূ (ঊ-কার ২ - ঝুলন্ত)"
            },
            "A_UUKar1": {
                "UnicodeKey": "#$09C2",
                "Value": "#$201A",
                "Comment": "ূ (ঊ-কার ১ - সাধারণ)"
            },
            "A_UUKar3": {
                "UnicodeKey": "#$09C2",
                "Value": "#$0192",
                "Comment": "ূ (ঊ-কার ৩ - রূ)"
            },
            "A_RRI": {
                "UnicodeKey": "#$098B",
                "Value": "#$0046",
                "Comment": "ঋ"
            },
            "A_RRIKar1": {
                "UnicodeKey": "#$09C3",
                "Value": "#$2026",
                "Comment": "ৃ (ঋ-কার ১ - সাধারণ)"
            },
            "A_RRIKar2": {
                "UnicodeKey": "#$09C3",
                "Value": "#$201E",
                "Comment": "ৃ (ঋ-কার ২ - ঝুলন্ত)"
            },
            "A_E": {
                "UnicodeKey": "#$098F",
                "Value": "#$0047",
                "Comment": "এ"
            },
            "A_EKar1": {
                "UnicodeKey": "#$09C7",
                "Value": "#$2020",
                "Comment": "ে (এ-কার ১ - সাধারণ)"
            },
            "A_EKar2": {
                "UnicodeKey": "#$09C7",
                "Value": "#$2021",
                "Comment": "ে (এ-কার ২ - ঝুলন্ত)"
            },
            "A_OI": {
                "UnicodeKey": "#$0990",
                "Value": "#$0048",
                "Comment": "ঐ"
            },
            "A_OIKar1": {
                "UnicodeKey": "#$09C8",
                "Value": "#$02C6",
                "Comment": "ৈ (ঐ-কার ১ - সাধারণ)"
            },
            "A_OIKar2": {
                "UnicodeKey": "#$09C8",
                "Value": "#$2030",
                "Comment": "ৈ (ঐ-কার ২ - ঝুলন্ত)"
            },
            "A_O": {
                "UnicodeKey": "#$0993",
                "Value": "#$0049",
                "Comment": "ও"
            },
            "A_OU": {
                "UnicodeKey": "#$0994",
                "Value": "#$004A",
                "Comment": "ঔ"
            },
            "A_OUKar": {
                "UnicodeKey": "#$09CC",
                "Value": "#$0160",
                "Comment": "ৌ (ঔ-কার)"
            }
        },
        "Symbols": {
            "A_Taka": {
                "UnicodeKey": "#$09F3",
                "Value": "#$0024",
                "Comment": "৳ (টাকা)"
            },
            "A_Dari": {
                "UnicodeKey": "#$0964",
                "Value": "#$007C",
                "Comment": "। (দাঁড়ি)"
            },
            "A_DoubleDanda": {
                "UnicodeKey": "#$0965",
                "Value": "#$005C",
                "Comment": "॥ (দ্বিত্ব দাঁড়ি)"
            },
            "A_Hasanta": {
                "UnicodeKey": "#$09CD",
                "Value": "#$0026",
                "Comment": "্ (হসন্ত)"
            },
            "A_StartDoubleQuote": {
                "UnicodeKey": "#$0022",
                "Value": "#$00D2",
                "Comment": "ডাবল (উদ্ধৃতি শুরু)"
            },
            "A_EndDoubleQuote": {
                "UnicodeKey": "#$0022",
                "Value": "#$00D3",
                "Comment": "ডাবল (উদ্ধৃতি শেষ)"
            },
            "A_StartSingleQuote": {
                "UnicodeKey": "#$0027",
                "Value": "#$00D4",
                "Comment": "' (একক উদ্ধৃতি শুরু)"
            },
            "A_EndSingleQuote": {
                "UnicodeKey": "#$0027",
                "Value": "#$00D5",
                "Comment": "' (একক উদ্ধৃতি শেষ)"
            }
        },
        "Consonants": {
            "A_K": {
                "UnicodeKey": "#$0995",
                "Value": "#$004B",
                "Comment": "ক"
            },
            "A_Kh": {
                "UnicodeKey": "#$0996",
                "Value": "#$004C",
                "Comment": "খ"
            },
            "A_G": {
                "UnicodeKey": "#$0997",
                "Value": "#$004D",
                "Comment": "গ"
            },
            "A_Gh": {
                "UnicodeKey": "#$0998",
                "Value": "#$004E",
                "Comment": "ঘ"
            },
            "A_NGA": {
                "UnicodeKey": "#$0999",
                "Value": "#$004F",
                "Comment": "ঙ"
            },
            "A_C": {
                "UnicodeKey": "#$099A",
                "Value": "#$0050",
                "Comment": "চ"
            },
            "A_Ch": {
                "UnicodeKey": "#$099B",
                "Value": "#$0051",
                "Comment": "ছ"
            },
            "A_J": {
                "UnicodeKey": "#$099C",
                "Value": "#$0052",
                "Comment": "জ"
            },
            "A_Jh": {
                "UnicodeKey": "#$099D",
                "Value": "#$0053",
                "Comment": "ঝ"
            },
            "A_NYA": {
                "UnicodeKey": "#$099E",
                "Value": "#$0054",
                "Comment": "ঞ"
            },
            "A_Tt": {
                "UnicodeKey": "#$099F",
                "Value": "#$0055",
                "Comment": "ট"
            },
            "A_Tth": {
                "UnicodeKey": "#$09A0",
                "Value": "#$0056",
                "Comment": "ঠ"
            },
            "A_Dd": {
                "UnicodeKey": "#$09A1",
                "Value": "#$0057",
                "Comment": "ড"
            },
            "A_Ddh": {
                "UnicodeKey": "#$09A2",
                "Value": "#$0058",
                "Comment": "ঢ"
            },
            "A_Nn": {
                "UnicodeKey": "#$09A3",
                "Value": "#$0059",
                "Comment": "ণ"
            },
            "A_T": {
                "UnicodeKey": "#$09A4",
                "Value": "#$005A",
                "Comment": "ত"
            },
            "A_Th": {
                "UnicodeKey": "#$09A5",
                "Value": "#$005F",
                "Comment": "থ"
            },
            "A_D": {
                "UnicodeKey": "#$09A6",
                "Value": "#$0060",
                "Comment": "দ"
            },
            "A_Dh": {
                "UnicodeKey": "#$09A7",
                "Value": "#$0061",
                "Comment": "ধ"
            },
            "A_N": {
                "UnicodeKey": "#$09A8",
                "Value": "#$0062",
                "Comment": "ন"
            },
            "A_P": {
                "UnicodeKey": "#$09AA",
                "Value": "#$0063",
                "Comment": "প"
            },
            "A_Ph": {
                "UnicodeKey": "#$09AB",
                "Value": "#$0064",
                "Comment": "ফ"
            },
            "A_B": {
                "UnicodeKey": "#$09AC",
                "Value": "#$0065",
                "Comment": "ব"
            },
            "A_Bh": {
                "UnicodeKey": "#$09AD",
                "Value": "#$0066",
                "Comment": "ভ"
            },
            "A_M": {
                "UnicodeKey": "#$09AE",
                "Value": "#$0067",
                "Comment": "ম"
            },
            "A_Z": {
                "UnicodeKey": "#$09AF",
                "Value": "#$0068",
                "Comment": "য"
            },
            "A_R": {
                "UnicodeKey": "#$09B0",
                "Value": "#$0069",
                "Comment": "র"
            },
            "A_L": {
                "UnicodeKey": "#$09B2",
                "Value": "#$006A",
                "Comment": "ল"
            },
            "A_Sh": {
                "UnicodeKey": "#$09B6",
                "Value": "#$006B",
                "Comment": "শ"
            },
            "A_SS": {
                "UnicodeKey": "#$09B7",
                "Value": "#$006C",
                "Comment": "ষ"
            },
            "A_S": {
                "UnicodeKey": "#$09B8",
                "Value": "#$006D",
                "Comment": "স"
            },
            "A_H": {
                "UnicodeKey": "#$09B9",
                "Value": "#$006E",
                "Comment": "হ"
            },
            "A_RR": {
                "UnicodeKey": "#$09DC",
                "Value": "#$006F",
                "Comment": "ড়"
            },
            "A_RRH": {
                "UnicodeKey": "#$09DD",
                "Value": "#$0070",
                "Comment": "ঢ়"
            },
            "A_Y": {
                "UnicodeKey": "#$09DF",
                "Value": "#$0071",
                "Comment": "য়"
            },
            "A_Khandata": {
                "UnicodeKey": "#$09CE",
                "Value": "#$0072",
                "Comment": "ৎ"
            },
            "A_Anushar": {
                "UnicodeKey": "#$0982",
                "Value": "#$0073",
                "Comment": "ং"
            },
            "A_Bisharga": {
                "UnicodeKey": "#$0983",
                "Value": "#$0074",
                "Comment": "ঃ"
            },
            "A_Chandra": {
                "UnicodeKey": "#$0981",
                "Value": "#$0075",
                "Comment": "ঁ"
            }
        },
        "FullForms": {
            "A_K_K": {
                "UnicodeKey": "#$0995#$09CD#$0995",
                "Value": "#$00B0",
                "Comment": "ক্ক"
            },
            "A_K_Tt": {
                "UnicodeKey": "#$0995#$09CD#$099F",
                "Value": "#$00B1",
                "Comment": "ক্ট"
            },
            "A_K_Ss_M": {
                "UnicodeKey": "#$0995#$09CD#$09B8#$09CD#$09AE",
                "Value": "#$00B2",
                "Comment": "ক্স্ম"
            },
            "A_K_T": {
                "UnicodeKey": "#$0995#$09CD#$09A4",
                "Value": "#$00B3",
                "Comment": "ক্ত"
            },
            "A_K_M": {
                "UnicodeKey": "#$0995#$09CD#$09AE",
                "Value": "#$00B4",
                "Comment": "ক্ম"
            },
            "A_K_R": {
                "UnicodeKey": "#$0995#$09CD#$09B0",
                "Value": "#$00B5",
                "Comment": "ক্র"
            },
            "A_K_Ss": {
                "UnicodeKey": "#$0995#$09CD#$09B7",
                "Value": "#$00B6",
                "Comment": "ক্ষ"
            },
            "A_K_S": {
                "UnicodeKey": "#$0995#$09CD#$09B8",
                "Value": "#$00B7",
                "Comment": "ক্স"
            },
            "A_G_Ukar": {
                "UnicodeKey": "#$0997#$09C1",
                "Value": "#$00B8",
                "Comment": "গু"
            },
            "A_G_G": {
                "UnicodeKey": "#$0997#$09CD#$0997",
                "Value": "#$00B9",
                "Comment": "গ্গ"
            },
            "A_G_D": {
                "UnicodeKey": "#$0997#$09CD#$09A6",
                "Value": "#$00BA",
                "Comment": "গ্দ"
            },
            "A_G_Dh": {
                "UnicodeKey": "#$0997#$09CD#$09A7",
                "Value": "#$00BB",
                "Comment": "গ্ধ"
            },
            "A_NGA_K": {
                "UnicodeKey": "#$0999#$09CD#$0995",
                "Value": "#$00BC",
                "Comment": "ঙ্ক"
            },
            "A_NGA_G": {
                "UnicodeKey": "#$0999#$09CD#$0997",
                "Value": "#$00BD",
                "Comment": "ঙ্গ"
            },
            "A_J_J": {
                "UnicodeKey": "#$099C#$09CD#$099C",
                "Value": "#$00BE",
                "Comment": "জ্জ"
            },
            "A_J_Jh": {
                "UnicodeKey": "#$099C#$09CD#$099D",
                "Value": "#$00C0",
                "Comment": "জ্ঝ"
            },
            "A_J_NYA": {
                "UnicodeKey": "#$099C#$09CD#$099E",
                "Value": "#$00C1",
                "Comment": "জ্ঞ"
            },
            "A_NYA_C": {
                "UnicodeKey": "#$099E#$09CD#$099A",
                "Value": "#$00C2",
                "Comment": "ঞ্চ"
            },
            "A_NYA_CH": {
                "UnicodeKey": "#$099E#$09CD#$099B",
                "Value": "#$00C3",
                "Comment": "ঞ্ছ"
            },
            "A_NYA_J": {
                "UnicodeKey": "#$099E#$09CD#$099C",
                "Value": "#$00C4",
                "Comment": "ঞ্জ"
            },
            "A_NYA_Jh": {
                "UnicodeKey": "#$099E#$09CD#$099D",
                "Value": "#$00C5",
                "Comment": "ঞ্ঝ"
            },
            "A_Tt_Tt": {
                "UnicodeKey": "#$099F#$09CD#$099F",
                "Value": "#$00C6",
                "Comment": "ট্ট"
            },
            "A_Dd_Dd": {
                "UnicodeKey": "#$09A1#$09CD#$09A1",
                "Value": "#$00C7",
                "Comment": "ড্ড"
            },
            "A_Nn_Tt": {
                "UnicodeKey": "#$09A3#$09CD#$099F",
                "Value": "#$00C8",
                "Comment": "ণ্ট"
            },
            "A_Nn_Tth": {
                "UnicodeKey": "#$09A3#$09CD#$09A0",
                "Value": "#$00C9",
                "Comment": "ণ্ঠ"
            },
            "A_NN_Dd": {
                "UnicodeKey": "#$09A3#$09CD#$09A1",
                "Value": "#$00D0",
                "Comment": "ণ্ড"
            },
            "A_T_T": {
                "UnicodeKey": "#$09A4#$09CD#$09A4",
                "Value": "#$00CB",
                "Comment": "ত্ত"
            },
            "A_T_Th": {
                "UnicodeKey": "#$09A4#$09CD#$09A5",
                "Value": "#$00CC",
                "Comment": "ত্থ"
            },
            "A_T_M": {
                "UnicodeKey": "#$09A4#$09CD#$09AE",
                "Value": "#$00CD",
                "Comment": "ত্ম"
            },
            "A_T_R": {
                "UnicodeKey": "#$09A4#$09CD#$09B0",
                "Value": "#$00CE",
                "Comment": "ত্র"
            },
            "A_D_D": {
                "UnicodeKey": "#$09A6#$09CD#$09A6",
                "Value": "#$00CF",
                "Comment": "দ্দ"
            },
            "A_D_Dh": {
                "UnicodeKey": "#$09A6#$09CD#$09A7",
                "Value": "#$00D7",
                "Comment": "দ্ধ"
            },
            "A_D_B": {
                "UnicodeKey": "#$09A6#$09CD#$09AC",
                "Value": "#$00D8",
                "Comment": "দ্ব"
            },
            "A_D_M": {
                "UnicodeKey": "#$09A6#$09CD#$09AE",
                "Value": "#$00D9",
                "Comment": "দ্ম"
            },
            "A_N_Tth": {
                "UnicodeKey": "#$09A8#$09CD#$09A5",
                "Value": "#$0161#$2019",
                "Comment": "ন্থ"
            },
            "A_N_Dd": {
                "UnicodeKey": "#$09A8#$09CD#$09A1",
                "Value": "#$00DB",
                "Comment": "ন্ড"
            },
            "A_N_Dh": {
                "UnicodeKey": "#$09A8#$09CD#$09A7",
                "Value": "#$00DC",
                "Comment": "ন্ধ"
            },
            "A_N_S": {
                "UnicodeKey": "#$09A8#$09CD#$09B8",
                "Value": "#$00DD",
                "Comment": "ন্স"
            },
            "A_P_Tt": {
                "UnicodeKey": "#$09AA#$09CD#$099F",
                "Value": "#$00DE",
                "Comment": "প্ট"
            },
            "A_P_T": {
                "UnicodeKey": "#$09AA#$09CD#$09A4",
                "Value": "#$00DF",
                "Comment": "প্ত"
            },
            "A_P_P": {
                "UnicodeKey": "#$09AA#$09CD#$09AA",
                "Value": "#$00E0",
                "Comment": "প্প"
            },
            "A_P_S": {
                "UnicodeKey": "#$09AA#$09CD#$09B8",
                "Value": "#$00E1",
                "Comment": "প্স"
            },
            "A_B_J": {
                "UnicodeKey": "#$09AC#$09CD#$099C",
                "Value": "#$00E2",
                "Comment": "ব্জ"
            },
            "A_B_D": {
                "UnicodeKey": "#$09AC#$09CD#$09A6",
                "Value": "#$00E3",
                "Comment": "ব্দ"
            },
            "A_B_Dh": {
                "UnicodeKey": "#$09AC#$09CD#$09A7",
                "Value": "#$00E4",
                "Comment": "ব্ধ"
            },
            "A_Bh_R": {
                "UnicodeKey": "#$09AD#$09CD#$09B0",
                "Value": "#$00E5",
                "Comment": "ভ্র"
            },
            "A_M_N": {
                "UnicodeKey": "#$09AE#$09CD#$09A8",
                "Value": "#$00A4#$0153",
                "Comment": "ম্ন"
            },
            "A_M_Ph": {
                "UnicodeKey": "#$09AE#$09CD#$09AB",
                "Value": "#$00E7",
                "Comment": "ম্ফ"
            },
            "A_L_K": {
                "UnicodeKey": "#$09B2#$09CD#$0995",
                "Value": "#$00E9",
                "Comment": "ল্ক"
            },
            "A_L_G": {
                "UnicodeKey": "#$09B2#$09CD#$0997",
                "Value": "#$00EA",
                "Comment": "ল্গ"
            },
            "A_L_Tt": {
                "UnicodeKey": "#$09B2#$09CD#$099F",
                "Value": "#$00EB",
                "Comment": "ল্ট"
            },
            "A_L_Dd": {
                "UnicodeKey": "#$09B2#$09CD#$09A1",
                "Value": "#$00EC",
                "Comment": "ল্ড"
            },
            "A_L_P": {
                "UnicodeKey": "#$09B2#$09CD#$09AA",
                "Value": "#$00ED",
                "Comment": "ল্প"
            },
            "A_L_Ph": {
                "UnicodeKey": "#$09B2#$09CD#$09AB",
                "Value": "#$00EE",
                "Comment": "ল্ফ"
            },
            "A_Sh_UKar": {
                "UnicodeKey": "#$09B6#$09C1",
                "Value": "#$00EF",
                "Comment": "শু"
            },
            "A_Sh_C": {
                "UnicodeKey": "#$09B6#$09CD#$099A",
                "Value": "#$00F0",
                "Comment": "শ্চ"
            },
            "A_Sh_Ch": {
                "UnicodeKey": "#$09B6#$09CD#$099B",
                "Value": "#$00F1",
                "Comment": "শ্ছ"
            },
            "A_Ss_Nn": {
                "UnicodeKey": "#$09B7#$09CD#$09A3",
                "Value": "#$00F2",
                "Comment": "ষ্ণ"
            },
            "A_Ss_Tt": {
                "UnicodeKey": "#$09B7#$09CD#$099F",
                "Value": "#$00F3",
                "Comment": "ষ্ট"
            },
            "A_Ss_Tth": {
                "UnicodeKey": "#$09B7#$09CD#$09A0",
                "Value": "#$00F4",
                "Comment": "ষ্ঠ"
            },
            "A_Ss_Ph": {
                "UnicodeKey": "#$09B7#$09CD#$09AB",
                "Value": "#$00F5",
                "Comment": "ষ্ফ"
            },
            "A_S_Kh": {
                "UnicodeKey": "#$09B8#$09CD#$0996",
                "Value": "#$00F6",
                "Comment": "স্খ"
            },
            "A_S_Tt": {
                "UnicodeKey": "#$09B8#$09CD#$099F",
                "Value": "#$00F7",
                "Comment": "স্ট"
            },
            "A_S_N": {
                "UnicodeKey": "#$09B8#$09CD#$09A8",
                "Value": "#$00F8",
                "Comment": "স্ন"
            },
            "A_S_Ph": {
                "UnicodeKey": "#$09B8#$09CD#$09AB",
                "Value": "#$00F9",
                "Comment": "স্ফ"
            },
            "A_H_UKar": {
                "UnicodeKey": "#$09B9#$09C1",
                "Value": "#$00FB",
                "Comment": "হু"
            },
            "A_H_RRIKar": {
                "UnicodeKey": "#$09B9#$09C3",
                "Value": "#$00FC",
                "Comment": "হৃ"
            },
            "A_H_N": {
                "UnicodeKey": "#$09B9#$09CD#$09A8",
                "Value": "#$00FD",
                "Comment": "হ্ন"
            },
            "A_H_M": {
                "UnicodeKey": "#$09B9#$09CD#$09AE",
                "Value": "#$00FE",
                "Comment": "হ্ম"
            },
            "A_Rr_G": {
                "UnicodeKey": "#$09DC#$09CD#$0997",
                "Value": "#$00FF",
                "Comment": "ড়্গ"
            }
        },
        "FirstHalfForms": {
            "A_Reph": {
                "Value": "#$00A9",
                "Comment": "্র (র-এর রেফ)"
            },
            "A_M_1H": {
                "Value": "#$00A4",
                "Comment": "ম-এর প্রথম খন্ড"
            },
            "A_Ss_1H": {
                "Value": "#$00AE",
                "Comment": "ষ-এর প্রথম খন্ড"
            },
            "A_S_1H_1": {
                "Value": "#$00AF",
                "Comment": "স-এর প্রথম খন্ড ১"
            },
            "A_N_1H_1": {
                "Value": "#$0161",
                "Comment": "ন-এর প্রথম খন্ড ১"
            },
            "A_S_1H_2": {
                "Value": "#$02C9",
                "Comment": "স-এর প্রথম খন্ড ২"
            },
            "A_D_1H_1": {
                "Value": "#$02DC",
                "Comment": "দ-এর প্রথম খন্ড ১"
            },
            "A_C_1H": {
                "Value": "#$201D",
                "Comment": "চ-এর প্রথম খন্ড"
            },
            "A_NGA_1H": {
                "Value": "#$2022",
                "Comment": "ঙ-এর প্রথম খন্ড"
            },
            "A_N_1H_2": {
                "Value": "#$203A",
                "Comment": "ন-এর প্রথম খন্ড ২"
            },
            "A_D_1H_2": {
                "Value": "#$2122",
                "Comment": "দ-এর প্রথম খন্ড ২"
            }
        },
        "SecondHalfForms": {
            "A_B_2H_1": {
                "Value": "#$005E",
                "Comment": "ব-এর দ্বিতীয় খন্ড ১"
            },
            "A_B_2H_2": {
                "Value": "#$00A1",
                "Comment": "ব-এর দ্বিতীয় খন্ড ২"
            },
            "A_BH_2H": {
                "Value": "#$00A2",
                "Comment": "ভ-এর দ্বিতীয় খন্ড"
            },
            "A_BH_R_2H": {
                "Value": "#$00A3",
                "Comment": "ভ্র-এর দ্বিতীয় খন্ড"
            },
            "A_M_2H_1": {
                "Value": "#$00A5",
                "Comment": "ম-এর দ্বিতীয় খন্ড ১"
            },
            "A_B_2H_3": {
                "Value": "#$00A6",
                "Comment": "ব-এর দ্বিতীয় খন্ড ৩"
            },
            "A_M_2H_2": {
                "Value": "#$00A7",
                "Comment": "ম-এর দ্বিতীয় খন্ড ২"
            },
            "A_ZFola": {
                "Value": "#$00A8",
                "Comment": "য-ফলা"
            },
            "A_RFola_1": {
                "Value": "#$00AA",
                "Comment": "র-ফলা ১"
            },
            "A_RFola_2": {
                "Value": "#$00AB",
                "Comment": "র-ফলা ২"
            },
            "A_L_2H_1": {
                "Value": "#$00AC",
                "Comment": "ল-এর দ্বিতীয় খন্ড ১"
            },
            "A_L_2H_2": {
                "Value": "#$00AD",
                "Comment": "ল-এর দ্বিতীয় খন্ড ২"
            },
            "A_T_R_2H": {
                "Value": "#$00BF",
                "Comment": "ত্র-এর দ্বিতীয় খন্ড"
            },
            "A_RFola_3": {
                "Value": "#$00D6",
                "Comment": "র-ফলা ৩"
            },
            "A_Nn_2H_1": {
                "Value": "#$00E8",
                "Comment": "ণ-এর দ্বিতীয় খন্ড ১"
            },
            "A_K_R_2H": {
                "Value": "#$0152",
                "Comment": "ক্র-এর দ্বিতীয় খন্ড"
            },
            "A_Nn_2H_2": {
                "UnicodeKey": "#$09A8",
                "Value": "#$0153",
                "Comment": "ন-এর দ্বিতীয় খন্ড"
            },
            "A_B_2H_4": {
                "Value": "#$0178",
                "Comment": "ব-এর দ্বিতীয় খন্ড ৪"
            },
            "A_T_2H": {
                "Value": "#$00CD",
                "Comment": "ত-এর দ্বিতীয় খন্ড"
            },
            "A_T_UKar_2H": {
                "Value": "#$2018",
                "Comment": "তু-এর দ্বিতীয় খন্ড"
            },
            "A_Th_2H": {
                "Value": "#$2019",
                "Comment": "থ-এর দ্বিতীয় খন্ড"
            },
            "A_K_2H": {
                "Value": "#$2039",
                "Comment": "ক-এর দ্বিতীয় খন্ড"
            },
            "A_L_2H_3": {
                "Value": "#$00F8",
                "Comment": "ল-এর দ্বিতীয় খন্ড ৩"
            }
        }
    },
    "FullFormReplacements": [
        {
            "Key": "#$002F#$003C#$003C",
            "Value": "#$201C",
            "Comment": "QuotedblLeft"
        },
        {
            "Key": "#$002F#$003E#$003E",
            "Value": "#$CA",
            "Comment": "QuotedblRight"
        },
        {
            "Key": "#$099A#$09CD#$09AC",
            "Value": "#$0050#$00A1",
            "Comment": "চ্ব → P¡"
        },
        {
            "Key": "#$0997#$09CD#$09A3",
            "Value": "#$004D#$0026#$0059",
            "Comment": "গ্ণ"
        },
        {
            "Key": "#$09A4#$09CD#$09AE",
            "Value": "#$005A#$00A5",
            "Comment": "ত্ম → Z¥"
        },
        {
            "Key": "#$09A6#$09CD#$09A6#$09CD#$09AC",
            "Value": "#$00CF#$00A1",
            "Comment": "দ্দ্ব → Ï¡"
        },
        {
            "Key": "#$09A8#$09CD#$09A0",
            "Value": "#$00DA",
            "Comment": "ন্ঠ → Ú"
        },
        {
            "Key": "#$09A8#$09CD#$09A4#$09CD#$09B0",
            "Value": "#$0161#$00BF",
            "Comment": "ন্ত্র → š¿"
        },
        {
            "Key": "#$09A6#$09CD#$09AD#$09CD#$09B0",
            "Value": "#$2122#$00A3",
            "Comment": "দ্ভ্র → ™£"
        },
        {
            "Key": "#$0995#$09CD#$09B7#$09CD#$09A8",
            "Value": "#$00FF#$00E8",
            "Comment": "ক্ষ্ন → ÿè"
        },
        {
            "Key": "#$09AC#$09CD#$099C#$09C1",
            "Value": "#$00E2#$0079",
            "Comment": "ব্জু → ây"
        },
        {
            "Key": "#$09AC#$09CD#$099C#$09C2",
            "Value": "#$00E2#$007E",
            "Comment": "ব্জূ → â~"
        },
        {
            "Key": "#$09AE#$09CD#$09B2",
            "Value": "#$00A4#$00F8",
            "Comment": "ম্ল → ¤ø"
        },
        {
            "Key": "#$09AE#$09CD#$09AA",
            "Value": "#$00A4#$00FA",
            "Comment": "ম্প"
        },
        {
            "Key": "#$09B2#$09CD#$09AC",
            "Value": "#$006A#$00A6",
            "Comment": "ল্ব → j¦"
        },
        {
            "Key": "#$09B8#$09CD#$09B2",
            "Value": "#$00AF#$00F8",
            "Comment": "স্ল → ¯ø"
        },
        {
            "Key": "#$09B9#$09CD#$09B2",
            "Value": "#$006E#$00AC",
            "Comment": "হ্ল → n¬"
        },
        {
            "Key": "#$09B7#$09CD#$0995#$09CD#$09B0",
            "Value": "#$00AE#$0152",
            "Comment": "ষ্ক্র → ®Œ"
        },
        {
            "Key": "#$09B8#$09CD#$0995#$09CD#$09B0",
            "Value": "#$00AF#$0152",
            "Comment": "স্ক্র → ¯Œ"
        },
        {
            "Key": "#$09B8#$09CD#$09A4#$09CD#$09B0",
            "Value": "#$00AF#$00BF",
            "Comment": "স্ত্র → ¯¿"
        },
        {
            "Key": "#$09A3#$09CD#$09A3",
            "Value": "#$0059#$0153",
            "Comment": "ণ্ণ → Yœ"
        },
        {
            "Key": "#$09AC#$09CD#$09A7#$09C1",
            "Value": "#$00E4#$007A",
            "Comment": "ব্ধু"
        },
        {
            "Key": "#$09AC#$09CD#$09A7#$09C2",
            "Value": "#$00E4#$201A",
            "Comment": "ব্ধূ"
        },
        {
            "Key": "#$09AC#$09CD#$09A7#$09C3",
            "Value": "#$00E4#$2026",
            "Comment": "ব্ধৃ"
        },
        {
            "Key": "#$09B6#$09CD#$09B2#$09C1",
            "Value": "#$006B#$00F8#$0079",
            "Comment": "শ্লু → køy"
        },
        {
            "Key": "#$09B6#$09CD#$09B2#$09C2",
            "Value": "#$006B#$00F8#$007E",
            "Comment": "শ্লূ → kø~"
        },
        {
            "Key": "#$09AB#$09CD#$09B2#$09C1",
            "Value": "#$0064#$00AC#$007A",
            "Comment": "ফ্লু → d¬z"
        },
        {
            "Key": "#$09B8#$09CD#$09A8",
            "Value": "#$00AF#$0153",
            "Comment": "স্ন → ¯œ"
        },
        {
            "Key": "#$09A8#$09CD#$09A4#$09CD#$09B0#$09C1",
            "Value": "#$0161#$00BF#$0079",
            "Comment": "ন্ত্রু → š¿y"
        },
        {
            "Key": "#$09A4#$09CD#$09A4#$09C1",
            "Value": "#$00CB#$007A",
            "Comment": "ত্তু"
        },
        {
            "Key": "#$09AE#$09CD#$09AD",
            "Value": "#$00A4#$00A2",
            "Comment": "ম্ভ"
        },
        {
            "Key": "#$09AE#$09CD#$09AD#$09CD#$09B0",
            "Value": "#$00A4#$00A3",
            "Comment": "ম্ভ্র"
        },
        {
            "Key": "#$09B9#$09CD#$09A3",
            "Value": "#$006E#$00E8",
            "Comment": "হ্ণ"
        },
        {
            "Key": "#$09B8#$09CD#$09AA",
            "Value": "#$00AF#$00FA",
            "Comment": "স্প"
        },
        {
            "Key": "স্প্ল",
            "Value": "#$AF#$FA#$F8",
            "Comment": "স্প্ল"
        },
        {
            "Key": "#$09B8#$09CD#$09AB",
            "Value": "#$00F9",
            "Comment": "স্ফ"
        },
        {
            "Key": "#$09B7#$09CD#$09AA",
            "Value": "#$00AE#$00FA",
            "Comment": "ষ্প"
        },
        {
            "Key": "#$09B7#$09CD#$09AB",
            "Value": "#$00F5",
            "Comment": "ষ্ফ"
        },
        {
            "Key": "#$0997#$09CD#$09A8",
            "Value": "#$004D#$0153",
            "Comment": "গ্ন"
        },
        {
            "Key": "#$0998#$09CD#$09A8",
            "Value": "#$004E#$0153",
            "Comment": "ঘ্ন"
        },
        {
            "Key": "#$0999#$09CD#$0995#$09CD#$09B7",
            "Value": "#$2022#$00B6",
            "Comment": "ঙ্ক্ষ"
        },
        {
            "Key": "#$09A4#$09CD#$09A8",
            "Value": "#$005A#$0153",
            "Comment": "ত্ন"
        },
        {
            "Key": "#$09A7#$09CD#$09A8",
            "Value": "#$0061#$0153",
            "Comment": "ধ্ন"
        },
        {
            "Key": "#$09A7#$09CD#$09A3",
            "Value": "#$0061#$0026#$0059",
            "Comment": "ধ্ণ"
        },
        {
            "Key": "#$09A8#$09CD#$09A3",
            "Value": "#$0062#$0026#$0059",
            "Comment": "ন্ণ → b&Y"
        },
        {
            "Key": "#$09AA#$09CD#$09A3",
            "Value": "#$0063#$0026#$0059",
            "Comment": "প্ণ → c&Y"
        },
        {
            "Key": "#$0995#$09CD#$09A3",
            "Value": "#$004B#$0026#$0059",
            "Comment": "ক্ণ → K&Y"
        },
        {
            "Key": "#$09DC#$09CD#$0997",
            "Value": "#$2014#$004D",
            "Comment": "ড়্গ"
        }
    ],
    "PreReplacements": [
        {
            "Key": "#$09CD#$0964",
            "Value": "#$005C",
            "Comment": "্। থেকে সরাসরি ব্যাকস্ল্যাশ"
        },
        {
            "Key": "#$2018",
            "Value": "#{A_StartSingleQuote}",
            "Comment": "ইউনিকোড ‘ (U+2018) → বিজোড় একক উদ্ধৃতি শুরু"
        },
        {
            "Key": "#$2019",
            "Value": "#{A_EndSingleQuote}",
            "Comment": "ইউনিকোড ’ (U+2019) → বিজোড় একক উদ্ধৃতি শেষ"
        },
        {
            "Key": "#$201C",
            "Value": "#{A_StartDoubleQuote}",
            "Comment": "ইউনিকোড “ (U+201C) → বিজোড় দ্বিত্ব উদ্ধৃতি শুরু"
        },
        {
            "Key": "#$201D",
            "Value": "#{A_EndDoubleQuote}",
            "Comment": "ইউনিকোড ” (U+201D) → বিজোড় দ্বিত্ব উদ্ধৃতি শেষ"
        }
    ],
    "PostReplacements": [
        {
            "Key": "#$0059#$00A1",
            "Value": "#$0059#$00A6",
            "Comment": "ণ্ব: সংশোধন Y¡ → Y¦"
        },
        {
            "Key": "#$00AF#$00CD#$0079",
            "Value": "#$00AF#$2018",
            "Comment": "স্তু"
        },
        {
            "Key": "#$0161#$00CD#$0079",
            "Value": "#$0161#$2018",
            "Comment": "ন্তু"
        }
    ],
    "VowelRules": {
        "#$09C1": {
            "default": "#{A_UKar2}",
            "mappings": [
                {
                    "consonants": "#$09B0",
                    "value": "#{A_UKar4}",
                    "alt": "#{A_UKar2}",
                    "toggle": "backspace",
                    "process": "pre",
                    "matchMode": 1
                },
                {
                    "consonants": "BaseLineLeft",
                    "value": "#{A_UKar1}",
                    "process": "pre",
                    "matchMode": 1
                },
                {
                    "consonants": "BaseLineRight",
                    "value": "#{A_UKar2}",
                    "process": "pre",
                    "matchMode": 1
                },
                {
                    "consonants": "Conjunction",
                    "value": "#{A_UKar2}",
                    "process": "pre",
                    "matchMode": 0
                },
                {
                    "consonants": "RuClusters",
                    "value": "#{A_UKar4}",
                    "alt": "#{A_UKar2}",
                    "toggle": "backspace",
                    "process": "pre",
                    "matchMode": 0
                },
                {
                    "consonants": "Customkar1",
                    "value": "#{A_UKar2}",
                    "process": "pre",
                    "matchMode": 1
                },
                {
                    "consonants": "RaPhalas1",
                    "value": "#{A_UKar2}",
                    "process": "post",
                    "matchMode": 1
                },
                {
                    "consonants": "RaPhalas2",
                    "value": "#{A_UKar1}",
                    "process": "post",
                    "matchMode": 1
                },
                {
                    "consonants": "RR_RRH",
                    "value": "#{A_UKar3}",
                    "process": "pre",
                    "matchMode": 1
                }
            ]
        },
        "#$09C2": {
            "default": "#{A_UUKar2}",
            "mappings": [
                {
                    "consonants": "#$09B0",
                    "value": "#{A_UUKar3}",
                    "alt": "#{A_UUKar2}",
                    "toggle": "backspace",
                    "process": "pre",
                    "matchMode": 1
                },
                {
                    "consonants": "BaseLineLeft",
                    "value": "#{A_UUKar1}",
                    "process": "pre",
                    "matchMode": 1
                },
                {
                    "consonants": "BaseLineRight",
                    "value": "#{A_UUKar2}",
                    "process": "pre",
                    "matchMode": 1
                },
                {
                    "consonants": "Conjunction",
                    "value": "#{A_UUKar2}",
                    "process": "pre",
                    "matchMode": 0
                },
                {
                    "consonants": "RuClusters",
                    "value": "#{A_UUKar3}",
                    "alt": "#{A_UUKar2}",
                    "toggle": "backspace",
                    "process": "pre",
                    "matchMode": 0
                },
                {
                    "consonants": "Customkar1",
                    "value": "#{A_UUKar2}",
                    "process": "pre",
                    "matchMode": 0
                },
                {
                    "consonants": "RaPhalas1",
                    "value": "#{A_UUKar2}",
                    "process": "post",
                    "matchMode": 1
                },
                {
                    "consonants": "RaPhalas2",
                    "value": "#{A_UUKar1}",
                    "process": "post",
                    "matchMode": 1
                }
            ]
        },
        "#$09C3": {
            "default": "#{A_RRIKar2}",
            "mappings": [
                {
                    "consonants": "BaseLineLeft",
                    "value": "#{A_RRIKar1}",
                    "process": "pre",
                    "matchMode": 1
                },
                {
                    "consonants": "BaseLineRight",
                    "value": "#{A_RRIKar2}",
                    "process": "pre",
                    "matchMode": 1
                },
                {
                    "consonants": "Conjunction",
                    "value": "#{A_RRIKar2}",
                    "process": "pre",
                    "matchMode": 0
                },
                {
                    "consonants": "RuClusters",
                    "value": "#{A_RRIKar2}",
                    "process": "pre",
                    "matchMode": 0
                },
                {
                    "consonants": "Customkar1",
                    "value": "#{A_RRIKar2}",
                    "process": "pre",
                    "matchMode": 0
                },
                {
                    "consonants": "RaPhalas1",
                    "value": "#{A_RRIKar2}",
                    "process": "post",
                    "matchMode": 1
                },
                {
                    "consonants": "RaPhalas2",
                    "value": "#{A_RRIKar1}",
                    "process": "post",
                    "matchMode": 1
                }
            ]
        }
    },
    "RaPhalaGroups": {
        "RaPhalas1": [
            "#{A_RFola_1}",
            "#{A_RFola_3}"
        ],
        "RaPhalas2": [
            "#{A_RFola_2}"
        ],
        "Connectors": []
    },
    "GroupKarCorrections": [],
    "ConsonantGroups": {
        "BelowBaseVariant": [
            "#$099F#$09CD#$09B0",
            "#$09A1#$09CD#$09B0",
            "#$09A2#$09CD#$09B0"
        ],
        "Conjunction": [
            "#$09AC#$09CD#$09B2"
        ],
        "Customkar1": [
            "#$09B8#$09CD#$09A4#$09CD#$09B0",
            "#$09A8#$09CD#$09A4#$09CD#$09B0",
            "#$09AE#$09CD#$09BC#$09B0",
            "#$09AE#$09CD#$09AD#$09CD#$09B0"
        ],
        "RuClusters": [
            "#$0996#$09CD#$09B0",
            "#$0997#$09CD#$09B0",
            "#$0998#$09CD#$09B0",
            "#$09A4#$09CD#$09B0",
            "#$09A6#$09CD#$09B0",
            "#$09A7#$09CD#$09B0",
            "#$09A5#$09CD#$09B0",
            "#$09A8#$09CD#$09B0",
            "#$09AA#$09CD#$09B0",
            "#$09AC#$09CD#$09B0",
            "#$09AD#$09CD#$09B0",
            "#$09AE#$09CD#$09B0",
            "#$09B6#$09CD#$09B0",
            "#$09B7#$09CD#$09B0",
            "#$09B8#$09CD#$09B0",
            "#$09B9#$09CD#$09B0"
        ],
        "BaseLineLeft": [
            "#$0995",
            "#$0999",
            "#$099A",
            "#$099B",
            "#$099D",
            "#$099E",
            "#$099F",
            "#$09A0",
            "#$09A1",
            "#$09A2",
            "#$09A4",
            "#$09AB",
            "#$09AD",
            "#$0995#$09CD#$0995",
            "#$0995#$09CD#$09B0",
            "#$0995#$09CD#$09A4",
            "#$0995#$09CD#$09B2",
            "#$0995#$09CD#$09B7",
            "#$09B8#$09CD#$0995",
            "#$09B7#$09CD#$09A3",
            "#$09B7#$09CD#$09AB",
            "#$09B9#$09CD#$09AE"
        ],
        "BaseLineRight": [
            "#$0996",
            "#$0997",
            "#$0998",
            "#$099C",
            "#$09A3",
            "#$09A5",
            "#$09A6",
            "#$09A7",
            "#$09A8",
            "#$09AA",
            "#$09AB",
            "#$09AC",
            "#$09AD",
            "#$09AE",
            "#$09AF",
            "#$09B0",
            "#$09B2",
            "#$09B6",
            "#$09B7",
            "#$09B8",
            "#$09B9",
            "#$09DF",
            "#{A_K_Ss_M}",
            "#{A_K_M}",
            "#{A_K_Ss}",
            "#{A_K_S}",
            "#{A_G_G}",
            "#{A_G_D}",
            "#{A_G_Dh}",
            "#{A_NGA_G}",
            "#{A_J_J}",
            "#{A_J_Jh}",
            "#{A_J_NYA}",
            "#{A_NYA_C}",
            "#{A_NYA_CH}",
            "#{A_NYA_J}",
            "#{A_NYA_Jh}",
            "#{A_T_Th}",
            "#{A_T_M}",
            "#{A_D_D}",
            "#{A_D_Dh}",
            "#{A_D_B}",
            "#{A_D_M}",
            "#{A_N_Tth}",
            "#{A_N_Dh}",
            "#{A_N_S}",
            "#{A_P_P}",
            "#{A_P_S}",
            "#{A_B_D}",
            "#{A_B_Dh}",
            "#{A_Bh_R}",
            "#{A_M_N}",
            "#{A_L_G}",
            "#{A_L_P}",
            "#{A_Ss_Nn}",
            "#{A_S_Kh}",
            "#{A_S_N}",
            "#{A_H_N}",
            "#{A_H_M}",
            "#{A_Rr_G}",
            "#$0999#$09CD#$0997",
            "#$09AE#$09CD#$09AC",
            "#$0997#$09CD#$09B2",
            "#$09B2#$09CD#$0997",
            "#$09B2#$09CD#$09AA"
        ],
        "RR_RRH": [
            "#$09DC",
            "#$09DD"
        ],
        "Rfola3": [
            "#$09AA",
            "#$0997",
            "#$09B6"
        ],
        "TKContext": [
            "#$0995",
            "#$09A4"
        ],
        "Rfola2Group": [
            "#{A_NGA_K}",
            "#{A_N_Dh}",
            "#{A_M_Ph}",
            "#{A_L_Ph}",
            "#{A_K_Ss}",
            "#$09AB",
            "#{A_K_T}",
            "#$09B9",
            "#{A_N_Tth}"
        ],
        "ConnectorsSwapGroup": [],
        "ConnectorsKeepGroup": []
    },
    "RfolaRules": [
        {
            "consonants": "Rfola3",
            "value": "#{A_RFola_3}",
            "replaceLen": 2
        },
        {
            "consonants": "Rfola2Group",
            "value": "#{A_RFola_2}",
            "replaceLen": 2
        },
        {
            "consonants": "default",
            "value": "#{A_RFola_1}",
            "replaceLen": 2
        }
    ],
    "KarCorrections": [
        {
            "char": "#{A_RR}",
            "from": "#{A_UUKar1}",
            "to": "#{A_UUKar2}",
            "Comment": "ড় + ঊকার ১ → ২"
        },
        {
            "char": "#{A_RRH}",
            "from": "#{A_UUKar1}",
            "to": "#{A_UUKar2}",
            "Comment": "ঢ় + ঊকার ১ → ২"
        }
    ]
}
"####;

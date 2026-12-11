# Robustness set (73 single utterances, 1.5-35 s)

| variant | median ms | mean ms | mean WER % | worst WER % | clips WER>20% | cased |
|---|---|---|---|---|---|---|
| baseline | 265 | 270 | 7.0 | 75 | 7 u26 u31 u34 u37 u46 u56 u68 | 46/73 |
| ctxopt | 121 | 145 | 45.6 | 1400 | 18 u14 u19 u21 u22 u23 u26 u28 u29 u31 u34 u37 u46 u49 u53 u57 u68 u71 u72 | 39/73 |
| prompt | 266 | 272 | 6.0 | 50 | 6 u26 u31 u37 u46 u56 u68 | 72/73 |
| ctxc-384-128 | 101 | 121 | 10.2 | 250 | 8 u19 u26 u31 u37 u46 u53 u68 u72 | 71/73 |
| ctxv | 101 | 134 | 6.5 | 75 | 7 u19 u26 u31 u37 u46 u68 u72 | 72/73 |
| combo-config | 185 | 189 | 6.0 | 50 | 6 u26 u31 u37 u46 u56 u68 | 72/73 |
| combo-all | 298 | 336 | 55.8 | 108 | 42 u06 u08 u12 u14 u15 u18 u19 u20 u23 u24 u25 u26 u27 u28 u29 u31 u34 u35 u36 u37 u40 u41 u42 u43 u46 u47 u48 u49 u51 u52 u53 u56 u57 u58 u59 u60 u61 u62 u63 u64 u65 u68 | 55/73 |
| combo-noflash | 88 | 109 | 6.5 | 75 | 7 u19 u26 u31 u37 u46 u68 u72 | 72/73 |
| combo-fa | 160 | 166 | 6.0 | 50 | 6 u26 u31 u37 u46 u56 u68 | 72/73 |
| combo-k2 | 147 | 153 | 6.0 | 50 | 6 u26 u31 u37 u46 u56 u68 | 72/73 |
| combo-k3 | 143 | 148 | 6.0 | 50 | 6 u26 u31 u37 u46 u56 u68 | 72/73 |
| live | 180 | 183 | 6.0 | 50 | 6 u26 u31 u37 u46 u56 u68 | 72/73 |
| live-q5 | 187 | 191 | 5.8 | 50 | 6 u26 u31 u37 u46 u56 u68 | 72/73 |
| live-f16 | 226 | 232 | 6.0 | 50 | 6 u26 u31 u37 u46 u56 u68 | 72/73 |

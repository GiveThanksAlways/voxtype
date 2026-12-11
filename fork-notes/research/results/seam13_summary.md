# Eager seam benchmark, voxtype v1.3.2 (stock vs merged)

20 clips: m28/l60/l90/l165 x 0/5/10/15/20 s leading silence; 28 s chunks; q8_0 + FA + prompt.
chunk-WER = WER against the unchunked transcript (errors caused by chunking only).

| variant | note | WER % | chunk-WER % | clips with chunk errors | words wrong vs unchunked | tail ms (median) |
|---|---|---|---|---|---|---|
| nochunk | whole clip, no chunking (reference for chunk-WER) | 4.74 | 0.00 | 0/20 | 0 | — |
| stock | stock v1.3.2: 1.5 s search, disjoint, smoothing | 5.86 | 2.10 | 15/20 | 120 | 223 |
| merged-ov0 | merged: 6 s search, disjoint, smoothing | 5.12 | 1.06 | 13/20 | 67 | 234 |
| merged-ov1 | merged: 6 s search, 1 s overlap + fuzzy stitch | 6.39 | 2.38 | 12/20 | 139 | 251 |
| merged-ov2 | merged: 6 s search, 2 s overlap + fuzzy stitch | 5.59 | 1.69 | 14/20 | 104 | 236 |
| nochunk-v110 | v1.1.0 whole clip (reference for the live build) | 5.28 | 0.00 | 0/20 | 0 | — |
| live-v110 | LIVE build: v1.1.0 + patch 07, 6 s search, 2 s overlap + fuzzy stitch | 6.44 | 2.62 | 15/20 | 192 | 224 |

## WER % by source clip (mean over the 5 offsets)

| variant | m28 | l60 | l90 | l165 |
|---|---|---|---|---|
| nochunk | 4.5 | 6.2 | 4.4 | 3.9 |
| stock | 5.1 | 7.7 | 4.7 | 6.0 |
| merged-ov0 | 4.5 | 6.1 | 5.3 | 4.6 |
| merged-ov1 | 4.8 | 9.0 | 4.6 | 7.2 |
| merged-ov2 | 5.1 | 6.4 | 4.5 | 6.4 |
| nochunk-v110 | 4.5 | 6.2 | 4.4 | 6.0 |
| live-v110 | 4.5 | 6.4 | 4.6 | 10.4 |

## Every difference from the unchunked transcript

### stock

- **m28_p00** (cuts at 27.8 s): …the raps and [opened → open]
- **m28_p05** (cuts at 26.8 s): …his own work [∅ → it]
- **l60_p00** (cuts at 27.3, 53.9 s): …sir frederick layton's [∅ → that]; …and mason's exquisite [idylls → idles]
- **l60_p05** (cuts at 26.6, 53.5 s): …and its results [occur most readily to the mind → are]; …jingo poem mr [birkett → burkett]; …landscapes smile at [∅ → work]
- **l60_p10** (cuts at 26.8, 54.6 s): …with christmas and [roast → rose priced and]; …whether sir frederick [leighton's → layton's]; …and mason's exquisite [idles → idylls]
- **l60_p15** (cuts at 26.8, 54.6 s): …whether sir frederick [layton's → leighton's]
- **l60_p20** (cuts at 26.6, 54.2, 82.0 s): …jingo poem mr [birkett → burkett]
- **l90_p10** (cuts at 27.8, 54.3, 82.3 s): …with equal lucidity [writing → painting]
- **l90_p15** (cuts at 27.5, 54.1, 81.0, 108.0 s): …art mr quilter [∅ → it]; …to mathematics and [finish → finnish]; …usually call pictures [∅ → it]; …a because you [are → were]
- **l90_p20** (cuts at 26.8, 54.7, 81.3, 109.0 s): …been made between [decorative → dexter's the record of]; …india on the [mantle → mantel]; …a because you [are → were]
- **l165_p00** (cuts at 27.9, 55.3, 81.9, 108.5, 136.1, 162.8 s): …only because i [wish → wished]; …all in fact [there is → there's]; …do in these [∅ → we have our]; …them all busy [not → 'not]; …busy not exactly [∅ → ']; …exactly returned calico [where → 'where]; …my brother now [∅ → ']; …now inquired shaggy [in → 'in]; …the metal forest [where → ' 'where]; …where is that [the → ' 'the]; …all our dominions [∅ → ']; …it just as [ruggedo → rigado]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …into the tight [loincloth → loin cloth]; …voice said and [the → a]
- **l165_p05** (cuts at 27.9, 55.4, 82.4, 110.4, 138.3, 164.9 s): …door the king [has fled in → is full of]; …all in fact [there is → there's]; …exactly returned calico [where is my brother now → ∅]; …it just as [ruggedo → rigado]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …voice said and [a → the]
- **l165_p10** (cuts at 27.1, 54.8, 81.7, 108.2, 135.7, 163.4 s): …all in fact [there is → there's]; …remarked betsy thoughtfully [∅ → okay]; …it just as [ruggedo → rigado]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → raggedo]; …into the tight [loincloth → loin cloth]; …thousands of spectators [were → ∅]
- **l165_p15** (cuts at 26.7, 54.2, 80.9, 108.8, 136.6, 164.1 s): …only because i [wished → wish]; …offered to help [∅ → he asked]; …all in fact [there is → there's]; …it just as [ruggedo → bergado]; …gong and then [∅ → it]; …into the tight [loincloth → loin cloth]; …voice said and [the → a]; …time buzzer sounded [one minute a voice said and the time buzzer sounded → ∅]
- **l165_p20** (cuts at 27.7, 55.5, 82.4, 109.8, 136.4, 163.0 s): … [it uses proper punctuation and capitalization → ∅]; …only because i [wish → wished]; …you i begged [ruggedo → rigado]; …send him away [but he would not do so → ∅]; …would not go [he → 'he]; …sleeps very steadily [∅ → ']; …the new king [i → 'i]; …work too hard [∅ → ']; …hard said shaggy [he → 'he]; …all in fact [there is → there's]; …them all busy [∅ → ']; …of these secret [ways → walls]; …it just as [ruggedo → bergato]; …into the tight [loincloth → loin cloth]

### merged-ov0

- **l60_p05** (cuts at 23.3, 50.6 s): …whether sir frederick [layton's → leighton's]
- **l60_p15** (cuts at 26.2, 49.2, 73.7 s): …jingo poem mr [birkett → burkett]
- **l60_p20** (cuts at 26.1, 54.0, 78.7 s): …jingo poem mr [birkett → burkett]
- **l90_p00** (cuts at 24.7, 48.7, 75.7 s): …tupper of painting [by harry quilter m a → ∅]
- **l90_p05** (cuts at 27.5, 53.7, 80.7 s): …tupper of painting [by harry quilter m a → ∅]
- **l90_p10** (cuts at 25.2, 48.9, 72.8, 95.7 s): …with equal lucidity [writing → painting]
- **l90_p15** (cuts at 24.2, 51.4, 77.8, 100.7 s): …decorative art and [∅ → art]
- **l90_p20** (cuts at 26.8, 50.1, 74.6, 102.6 s): …to mathematics and [finish → finnish]; …india on the [mantle → mantel]
- **l165_p00** (cuts at 23.1, 50.4, 73.7, 97.7, 119.8, 142.9 s): …only because i [wish → wished]; …king has fled [the → a]; …all in fact [there is → there's]; …it just as [ruggedo → virgato]; …into the tight [loincloth → loin cloth]; …voice said and [the → a]
- **l165_p05** (cuts at 27.9, 55.4, 78.7, 102.7, 124.8, 147.9 s): …door the king [has fled in → is full of]; …all in fact [there is → there's]; …exactly returned calico [where is my brother now → ∅]; …it just as [ruggedo → virgato]; …into the tight [loincloth → loin cloth]
- **l165_p10** (cuts at 26.4, 52.0, 77.7, 103.9, 126.4, 152.9 s): …it just as [ruggedo → bergato]; …into the tight [loincloth → loin cloth]
- **l165_p15** (cuts at 26.4, 52.6, 80.3, 106.1, 131.4, 157.9 s): …only because i [wished → wish]; …it just as [ruggedo → bergato]; …into the tight [loincloth → loin cloth]; …voice said and [the → a]; …time buzzer sounded [one minute a voice said and the time buzzer sounded → ∅]
- **l165_p20** (cuts at 22.8, 48.2, 72.6, 97.4, 125.4, 151.1, 176.6 s): …only because i [wish → wished]; …king has fled [in → a]; …where is that [∅ → the metal forest is in the great domed cavern]; …voice said and [a → the]

### merged-ov1

- **m28_p15** (cuts at 23.7 s): …usually call pictures [∅ → it]
- **l60_p00** (cuts at 24.0, 45.6 s): …jingo poem mr [burkett → birkett]
- **l60_p10** (cuts at 25.4, 47.0 s): …of the year [with christmas and roast beef looming before us similes drawn from eating and its results occur most readily to the mind → ∅]; …jingo poem mr [birkett → burkett]
- **l60_p15** (cuts at 26.2, 49.2, 73.7 s): …jingo poem mr [birkett → burkett]
- **l60_p20** (cuts at 26.1, 48.3, 73.4 s): …jingo poem mr [birkett → burkett]
- **l90_p10** (cuts at 25.2, 48.9, 72.8, 95.7 s): …with equal lucidity [writing → painting]; …usually call pictures [∅ → the picture]
- **l90_p20** (cuts at 26.8, 50.1, 74.6, 95.7 s): …are how delicate [in → an]; …to mathematics and [finish → finnish]; …india on the [mantle → mantel]
- **l165_p00** (cuts at 23.1, 46.4, 71.7, 97.7, 119.7, 142.9 s): …only because i [wish → wished]; …they had been [threads the little girl had been → ∅]; …king has fled [the → in]; …all in fact [there is → there's]; …inquired shaggy in [the metal forest where is that → ∅]; …it just as [ruggedo → virgato]; …the royal cavern [∅ → calico paused]; …his hand the [scepter → sceptre]; …into the tight [loincloth → loin cloth]; …voice said and [the → a]
- **l165_p05** (cuts at 27.9, 51.4, 76.7, 102.7, 124.7, 147.9 s): …as if they [had been threads the little girl → ∅]; …all in fact [there is → there's]; …my brother now [where is my brother now → ∅]; …inquired shaggy in [the metal forest where is that → ∅]; …it just as [ruggedo → virgato]; …the royal cavern [∅ → calico paused]; …his hand the [scepter → sceptre]; …into the tight [loincloth → loin cloth]
- **l165_p10** (cuts at 26.4, 52.0, 77.7, 103.9, 126.4, 152.9 s): …calico where is [my brother now inquired shaggy in the metal forest where is → ∅]; …sure he didn't [∅ → i didn't]; …it just as [ruggedo → bergato]; …into the tight [loincloth → loin cloth]
- **l165_p15** (cuts at 26.4, 52.6, 76.9, 99.0, 123.5, 146.1, 171.6 s): …only because i [wished → wish]; …send him away [but he would not do so i also offered to help your brother to escape → ∅]; …true agreed calico [calico → ∅]; …it just as [ruggedo → rigado]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …time buzzer sounded [one minute a voice said and the time buzzer sounded → ∅]
- **l165_p20** (cuts at 22.8, 48.2, 72.6, 93.7, 117.7, 139.7, 162.9 s): …king has fled [in → the]; …the metal forest [where is that the metal forest → ∅]; …it just as [ruggedo → virgato]; …the royal cavern [∅ → calico paused]; …his hand the [scepter → sceptre]; …into the tight [loincloth → loin cloth]

### merged-ov2

- **m28_p05** (cuts at 23.5 s): …the furnishing upholsterer [∅ → warnishing upholsterer]
- **l60_p00** (cuts at 24.0, 45.6 s): …jingo poem mr [burkett → birkett]
- **l60_p05** (cuts at 23.3, 44.6 s): …whether sir frederick [layton's → leighton's]; …up guards and [adam → atom]; …and mason's exquisite [idylls → idles]
- **l60_p10** (cuts at 25.4, 47.0, 68.7 s): …jingo poem mr [birkett → burkett]; …a cheerful slap [on → in]
- **l60_p15** (cuts at 26.2, 49.2, 73.7 s): …jingo poem mr [birkett → burkett]; …a cheerful slap [on → in]
- **l60_p20** (cuts at 26.1, 48.3, 73.4 s): …and mason's exquisite [idles → idylls]; …jingo poem mr [birkett → burkett]
- **l90_p10** (cuts at 25.2, 48.9, 72.8, 95.7 s): …with equal lucidity [writing → painting]; …what we usually [call → called]
- **l90_p15** (cuts at 24.2, 45.1, 69.6, 90.7 s): …to mathematics and [finish → finnish]
- **l90_p20** (cuts at 26.8, 50.1, 74.6, 95.7 s): …are how delicate [in → an]; …india on the [mantle → mantel]
- **l165_p00** (cuts at 23.1, 46.4, 71.7, 97.6, 119.7, 142.9 s): …only because i [wish → wished]; …king has fled [the → in]; …the new king [i → 'i]; …work too hard [∅ → ']; …hard said shaggy [he → 'he]; …all in fact [there is → there's]; …them all busy [not → ' 'not]; …busy not exactly [∅ → ']; …exactly returned calico [where → 'where]; …my brother now [∅ → ']; …it just as [ruggedo → virgato]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …into the tight [loincloth → loin cloth]; …voice said and [the → a]
- **l165_p05** (cuts at 27.9, 51.4, 76.7, 102.6, 124.7, 147.9 s): …as if they [had been threads the little girl → ∅]; …the new king [i → 'i]; …work too hard [∅ → ']; …hard said shaggy [he → 'he]; …all in fact [there is → there's]; …them all busy [not → ' 'not]; …busy not exactly [∅ → ']; …exactly returned calico [where → 'where]; …my brother now [where is my brother now → ']; …it just as [ruggedo → virgato]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …into the tight [loincloth → loin cloth]
- **l165_p10** (cuts at 26.4, 52.0, 77.7, 101.1, 126.4, 146.6, 172.3 s): …only because i [wished → wish]; …it just as [ruggedo → virgato]; …into the tight [loincloth → loin cloth]; …voice said and [a → the]
- **l165_p15** (cuts at 26.4, 47.7, 67.8, 88.7, 112.7, 134.7, 157.9 s): …only because i [wished → wish]; …all in fact [there is → there's]; …inquired shaggy in [the metal forest where is that → ∅]; …it just as [ruggedo → brigado]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …into the tight [loincloth → loin cloth]; …voice said and [the → a]; …time buzzer sounded [one minute a voice said and the time buzzer sounded → ∅]
- **l165_p20** (cuts at 22.8, 48.2, 72.6, 93.7, 117.7, 139.7, 162.9 s): …only because i [wish → wished]; …door the king [has → is]; …all in fact [there is → there's]; …inquired shaggy in [the metal forest where is that → ∅]; …it just as [ruggedo → brigado]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …into the tight [loincloth → loin cloth]

### live-v110

- **l60_p00** (cuts at ? s): …jingo poem mr [burkett → birkett]
- **l60_p05** (cuts at ? s): …whether sir frederick [layton's → leighton's]; …up guards and [adam → atom]; …and mason's exquisite [idylls → idles]
- **l60_p10** (cuts at ? s): …jingo poem mr [birkett → burkett]; …a cheerful slap [on → in]
- **l60_p15** (cuts at ? s): …jingo poem mr [birkett → burkett]; …a cheerful slap [on → in]
- **l60_p20** (cuts at ? s): …and mason's exquisite [idles → idylls]; …jingo poem mr [birkett → burkett]
- **l90_p00** (cuts at ? s): …a because you [are → were]
- **l90_p05** (cuts at ? s): …what we usually [call → called]
- **l90_p10** (cuts at ? s): …with equal lucidity [writing → painting]; …what we usually [call → called]
- **l90_p15** (cuts at ? s): …to mathematics and [finish → finnish]
- **l90_p20** (cuts at ? s): …are how delicate [in → an]; …to mathematics and [finish → finnish]; …india on the [mantle → mantel]
- **l165_p00** (cuts at ? s): …only because i [wish → wished]; …king has fled [the → in]; …the new king [i → 'i]; …work too hard [∅ → ']; …hard said shaggy [he → 'he]; …all in fact [there is → there's]; …them all busy [not → ' 'not]; …busy not exactly [∅ → ']; …exactly returned calico [where → 'where]; …my brother now [∅ → ']; …it just as [ruggedo → burgado]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …into the tight [loincloth → loin cloth]
- **l165_p05** (cuts at ? s): …as if they [had been threads the little girl → ∅]; …the new king [i → 'i]; …work too hard [∅ → ']; …hard said shaggy [he → 'he]; …all in fact [there is → there's]; …them all busy [not → ' 'not]; …busy not exactly [∅ → ']; …exactly returned calico [where → 'where]; …my brother now [where is my brother now where is my brother now → ']; …it just as [rigado → burgado]; …into the tight [loincloth → loin cloth]
- **l165_p10** (cuts at ? s): …them all busy [not exactly returned calico where is my brother now where is my brother now where is my brother now where is my brother now where is my brother now where is my brother now where is my brother now inquired shaggy in the metal forest where is that where is that the metal forest is in the great domed cavern the largest in all our dominions replied calico → it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization it uses proper punctuation and naturalization]; …voice said and [a → the]; …time buzzer sounded [thank you → ∅]
- **l165_p15** (cuts at ? s): …only because i [wished → wish]; …all in fact [there is → there's]; …inquired shaggy in [the metal forest where is that → ∅]; …it just as [ruggedo → burgado]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …into the tight [loincloth → loin cloth]; …time buzzer sounded [one minute a voice said and the time buzzer sounded → ∅]
- **l165_p20** (cuts at ? s): …proper punctuation and [capitalization → naturalness]; …door the king [has → is]; …king i hope [he doesn't work too hard said shaggy he → 'he]; …all in fact [there is → there's]; …them all busy [not → ' 'not]; …busy not exactly [∅ → ']; …exactly returned calico [where → 'where]; …my brother now [∅ → ']; …now inquired shaggy [in the metal forest where is that → 'in]; …it just as [ruggedo → burgado]; …the throne wearing [ruggedo's → rigado's]; …the scepter which [ruggedo → rigado]; …into the tight [loincloth → loin cloth]; …voice said and [a → the]

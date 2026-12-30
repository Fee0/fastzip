# Results

MB/s of uncompressed data, median of the timed runs. Higher is faster.

The "Unzip to disk" tables were measured right after deleting files, which slows down sets with many files. Trust compare.jsonl and duel.txt there.

## Unzip in memory, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | media |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| fastzip[1 thread] | **1730** | 1532 | 1315 | 1468 | 3733 | 184 | 12967 | 1758 |
| rawzip+libdeflater | **1096** | 844 | 943 | 626 | 1681 | 147 | 11830 | 1301 |
| tinyzip+flate2[zlib-rs] | **932** | 699 | 725 | 567 | 1722 | 69 | 10709 | 1679 |
| zip[zlib-ng] | **765** | 545 | 649 | 412 | 1390 | 69 | 8048 | 1363 |
| zip | **656** | 470 | 502 | 337 | 1035 | 54 | 8286 | 1424 |
| arcforge-zip | **652** | 460 | 478 | 358 | 1050 | 52 | 8187 | 1421 |
| rawzip+flate2[zlib-rs] | **638** | 568 | 629 | 495 | 1169 | 67 | 2672 | 1168 |
| eazip | **521** | 361 | 362 | 243 | 765 | 37 | 8360 | 1377 |
| apk-info-zip | **520** | 470 | 461 | 376 | 895 | 47 | 3187 | 937 |
| zip[miniz_oxide] | **495** | 337 | 356 | 243 | 719 | 33 | 8121 | 1298 |
| zip-forensic-core | **494** | 348 | 334 | 239 | 768 | 32 | 8090 | 1301 |
| piz | **490** | 335 | 347 | 240 | 733 | 32 | 8199 | 1281 |
| unarc-rs | **467** | 446 | 534 | 342 | 686 | 44 | 2037 | 966 |
| astral_async_zip | **465** | 338 | 335 | 247 | 707 | 22 | 8118 | 1294 |
| async_zip | **462** | 341 | 339 | 220 | 739 | 22 | 8196 | 1316 |
| zip-codec | **424** | 407 | 445 | 275 | 592 | 68 | 1618 | 759 |
| rc-zip-sync | **417** | 367 | 283 | 252 | 774 | 13 | 6525 | 1282 |
| rc-zip-tokio | **410** | 362 | 301 | 241 | 733 | 13 | 6278 | 1273 |
| lo_zip | **347** | 286 | 368 | 209 | 490 | 55 | 1536 | 657 |
| s-zip | **316** | 308 | 228 | 234 | 777 | 6.5 | 3487 | 1093 |
| oxiarc-archive | **309** | 273 | 323 | 222 | 377 | 39 | 1747 | 540 |
| zipcore | **292** | 282 | 332 | 213 | 437 | 31 | 937 | 723 |
| paperpaw-zip | **198** | 206 | 195 | 162 | 272 | 43 | 444 | 354 |
| consus-zip | **160** | 176 | 171 | 134 | 229 | 27 | 402 | 268 |
| munzip | **155** | 155 | 154 | 119 | 237 | 10 | 2013 | 162 |
| stream-unzip | **150** | 142 | 166 | 115 | 232 | 41 | 487 | 137 |
| omnizip | **118** | 108 | 107 | 93 | 145 | 30 | 445 | 149 |
| unzipper | - | fails | fails | fails | fails | 4.7 | 2028 | fails |

## Unzip in memory, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | media |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| fastzip | **4080** | 3911 | 6896 | 1454 | 7833 | 533 | 32324 | 3559 |
| rawzip+libdeflater+rayon | **2589** | 2077 | 4707 | 636 | 3257 | 385 | 35550 | 2806 |
| piz+rayon | **985** | 1212 | 1266 | 238 | 1849 | 18 | 26426 | 2844 |
| lzip-parallel | **910** | 1350 | 677 | 430 | 2498 | 216 | 1703 | 1437 |

## Zip in memory, deflate level 6, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | media | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| fastzip[1 thread] | **169** | 116 | 116 | 127 | 101 | 67 | 1029 | 333 | 31.3% |
| zip[zlib-ng] | **49** | 66 | 73 | 58 | 86 | 17 | 42 | 43 | 32.5% |
| zip | **48** | 66 | 68 | 55 | 78 | 16 | 45 | 46 | 32.5% |
| arcforge-zip | **48** | 64 | 69 | 56 | 79 | 15 | 43 | 44 | 32.5% |
| ldeflate[1 worker] | **42** | 27 | 39 | 21 | 55 | 24 | 45 | 187 | 32.3% |
| rawzip+flate2[zlib-rs] | **41** | 66 | 68 | 56 | 80 | 5.0 | 44 | 46 | 32.5% |
| oxiarc-archive | **32** | 29 | 40 | 23 | 61 | 12 | 42 | 44 | 32.2% |
| zip[miniz_oxide] | **29** | 27 | 41 | 23 | 42 | 13 | 34 | 37 | 32.1% |
| zipcore | **29** | 26 | 40 | 22 | 40 | 13 | 34 | 37 | 32.1% |
| async-deflate-zip | **28** | 27 | 40 | 21 | 40 | 11 | 35 | 37 | 32.1% |
| async_zip | **28** | 25 | 40 | 23 | 40 | 11 | 34 | 36 | 32.1% |
| astral_async_zip | **27** | 26 | 40 | 21 | 40 | 11 | 35 | 36 | 32.1% |
| eazip | **26** | 26 | 39 | 21 | 39 | 7.5 | 33 | 36 | 32.1% |
| s-zip | **25** | 26 | 40 | 22 | 41 | 5.7 | 33 | 36 | 32.1% |
| consus-zip | **25** | 25 | 35 | 22 | 38 | 7.6 | 31 | 34 | 32.1% |
| omnizip | **20** | 20 | 27 | 16 | 39 | 6.6 | 24 | 24 | 32.2% |

## Zip in memory, deflate level 6, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | media | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| fastzip | **628** | 751 | 813 | 778 | 731 | 216 | 855 | 599 | 31.3% |
| ldeflate | **257** | 255 | 292 | 183 | 468 | 111 | 222 | 468 | 32.3% |
| zip[zlib-ng]+rayon | **138** | 233 | 511 | 55 | 288 | 25 | 198 | 101 | 32.5% |
| zip+rayon | **130** | 214 | 456 | 54 | 269 | 20 | 206 | 107 | 32.5% |
| arcforge-zip+rayon | **128** | 214 | 467 | 54 | 250 | 19 | 209 | 108 | 32.5% |
| mtzip | **75** | 84 | 340 | 21 | 135 | 10 | 167 | 89 | 32.1% |
| zip[miniz_oxide]+rayon | **72** | 87 | 274 | 22 | 136 | 10 | 166 | 85 | 32.1% |
| omnizip+parallel(16) | **60** | 62 | 129 | 16 | 127 | 29 | 98 | 59 | 32.2% |

## Unzip to disk, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | media |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| fastzip[1 thread] | **278** | 977 | 44 | 974 | 1695 | 1.0 | 1869 | 909 |
| fastzip[1 thread, timestamps] | **226** | 974 | 15 | 968 | 1696 | 0.8 | 1730 | 911 |
| exarch-core | **144** | 430 | 20 | 328 | 844 | 0.7 | 1279 | 647 |
| zip[zlib-ng] | **128** | 419 | 19 | 319 | 860 | 0.4 | 1275 | 495 |
| zip | **124** | 358 | 21 | 286 | 694 | 0.4 | 1376 | 521 |
| arcforge-zip | **119** | 341 | 18 | 271 | 688 | 0.4 | 1338 | 521 |
| zip[miniz_oxide] | **109** | 295 | 18 | 207 | 529 | 0.4 | 1387 | 509 |
| ripunzip[single] | **94** | 268 | 14 | 229 | 370 | 0.8 | 604 | 399 |
| s-zip | **92** | 183 | 26 | 157 | 295 | 0.7 | 998 | 393 |
| eazip | **88** | 226 | 16 | 164 | 384 | 0.7 | 594 | 416 |
| safe_unzip | **85** | 248 | 13 | 184 | 391 | 0.5 | 620 | 462 |
| zipcore | **78** | 250 | 12 | 178 | 417 | 0.3 | 480 | 472 |
| unzip | **61** | 163 | 17 | 127 | 222 | 0.7 | 222 | 251 |

## Unzip to disk, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | media |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| fastzip[timestamps] | **692** | 2812 | 206 | 1179 | 4057 | 2.1 | 5436 | 2351 |
| fastzip | **646** | 2683 | 71 | 1184 | 4467 | 3.5 | 5559 | 2372 |
| ripzip | **358** | 1473 | 113 | 406 | 2660 | 1.8 | 2420 | 992 |
| zip[zlib-ng]+rayon | **298** | 1322 | 43 | 335 | 2597 | 1.2 | 4320 | 787 |
| zip+rayon | **285** | 1155 | 60 | 285 | 1838 | 1.3 | 4376 | 734 |
| arcforge-zip+rayon | **247** | 1172 | 20 | 278 | 1896 | 1.3 | 4310 | 788 |
| zip[miniz_oxide]+rayon | **225** | 975 | 39 | 207 | 1490 | 1.3 | 2595 | 750 |
| piz+rayon | **223** | 784 | 67 | 183 | 1180 | 2.7 | 1330 | 684 |
| eazip+parallel | **166** | 661 | 57 | 172 | 1159 | 2.4 | 473 | 393 |
| ripunzip | **123** | 670 | 23 | 215 | 1057 | 1.6 | 276 | 277 |
| zip-codec | **97** | 233 | 29 | 200 | 472 | 1.2 | 350 | 297 |

## Zip from disk, deflate level 6, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | media | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| fastzip[1 thread] | **116** | 113 | 83 | 120 | 111 | 4.5 | 1343 | 376 | 31.3% |
| zip-codec | **36** | 61 | 50 | 51 | 72 | 3.8 | 40 | 41 | 32.5% |
| zip[zlib-ng] | **35** | 62 | 52 | 52 | 84 | 3.0 | 38 | 42 | 32.5% |
| arcforge-zip | **35** | 62 | 53 | 55 | 73 | 2.9 | 40 | 44 | 32.5% |
| zip | **35** | 63 | 53 | 52 | 76 | 2.7 | 43 | 45 | 32.5% |
| exarch-core | **34** | 63 | 48 | 56 | 81 | 2.0 | 42 | 46 | 32.5% |
| zip[miniz_oxide] | **21** | 25 | 33 | 21 | 39 | 2.8 | 32 | 35 | 32.1% |
| fbz[1 thread] | **21** | 31 | 27 | 22 | 38 | 1.9 | 40 | 40 | 32.5% |

## Zip from disk, deflate level 6, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | media | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| fastzip | **529** | 712 | 556 | 746 | 725 | 29 | 1561 | 1172 | 31.3% |
| zip[zlib-ng]+rayon | **115** | 225 | 356 | 54 | 272 | 13 | 194 | 94 | 32.5% |
| zip+rayon | **110** | 204 | 350 | 53 | 253 | 10 | 197 | 103 | 32.5% |
| arcforge-zip+rayon | **108** | 215 | 352 | 52 | 254 | 8.8 | 193 | 101 | 32.5% |
| ripzip | **107** | 216 | 253 | 53 | 237 | 15 | 158 | 98 | 32.5% |
| fbz | **73** | 111 | 65 | 192 | 132 | 4.0 | 167 | 90 | 32.5% |
| mtzip | **72** | 81 | 280 | 21 | 137 | 11 | 164 | 85 | 32.1% |
| zip[miniz_oxide]+rayon | **70** | 84 | 235 | 22 | 136 | 10 | 161 | 84 | 32.1% |
| zip-codec+parallelism(16) | **38** | 61 | 65 | 53 | 72 | 4.7 | 41 | 42 | 32.5% |
| s-zip+parallel(16) | **25** | 67 | 25 | 16 | 124 | 0.3 | 115 | 55 | 32.1% |

## Failures

- `unzipper` read enwik8: error: Decompression failed
- `unzipper` read logs: error: Decompression failed
- `unzipper` read media: error: Decompression failed
- `unzipper` read silesia: error: Decompression failed
- `unzipper` read source: error: Decompression failed

## Noise

Median interquartile range / median over 681 cases: 6%. Widest:

- 298% extract fastzip[timestamps] source
- 283% extract zip+rayon incompressible
- 170% extract zip[miniz_oxide]+rayon incompressible
- 149% extract fastzip[1 thread, timestamps] tiny
- 141% extract ripzip source
- 134% extract ripunzip source
- 131% extract fastzip source
- 116% extract eazip+parallel source
- 112% extract ripzip incompressible
- 92% extract zip[zlib-ng]+rayon source

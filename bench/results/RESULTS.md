# Results

MB/s of uncompressed data, median of the timed runs. Higher is faster.

## Unzip in memory, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible |
|---|---:|---:|---:|---:|---:|---:|---:|
| rawzip+libdeflater | **1065** | 844 | 943 | 626 | 1681 | 147 | 11830 |
| tinyzip+flate2[zlib-rs] | **845** | 699 | 725 | 567 | 1722 | 69 | 10709 |
| zip[zlib-ng] | **694** | 545 | 649 | 412 | 1390 | 69 | 8048 |
| rawzip+flate2[zlib-rs] | **577** | 568 | 629 | 495 | 1169 | 67 | 2672 |
| zip | **577** | 470 | 502 | 337 | 1035 | 54 | 8286 |
| arcforge-zip | **573** | 460 | 478 | 358 | 1050 | 52 | 8187 |
| apk-info-zip | **471** | 470 | 461 | 376 | 895 | 47 | 3187 |
| eazip | **443** | 361 | 362 | 243 | 765 | 37 | 8360 |
| zip[miniz_oxide] | **422** | 337 | 356 | 243 | 719 | 33 | 8121 |
| zip-forensic-core | **420** | 348 | 334 | 239 | 768 | 32 | 8090 |
| piz | **418** | 335 | 347 | 240 | 733 | 32 | 8199 |
| unarc-rs | **414** | 446 | 534 | 342 | 686 | 44 | 2037 |
| astral_async_zip | **392** | 338 | 335 | 247 | 707 | 22 | 8118 |
| async_zip | **389** | 341 | 339 | 220 | 739 | 22 | 8196 |
| zip-codec | **385** | 407 | 445 | 275 | 592 | 68 | 1618 |
| rc-zip-sync | **346** | 367 | 283 | 252 | 774 | 13 | 6525 |
| rc-zip-tokio | **340** | 362 | 301 | 241 | 733 | 13 | 6278 |
| lo_zip | **312** | 286 | 368 | 209 | 490 | 55 | 1536 |
| oxiarc-archive | **281** | 273 | 323 | 222 | 377 | 39 | 1747 |
| s-zip | **257** | 308 | 228 | 234 | 777 | 6.5 | 3487 |
| zipcore | **251** | 282 | 332 | 213 | 437 | 31 | 937 |
| paperpaw-zip | **180** | 206 | 195 | 162 | 272 | 43 | 444 |
| munzip | **154** | 155 | 154 | 119 | 237 | 10 | 2013 |
| stream-unzip | **153** | 142 | 166 | 115 | 232 | 41 | 487 |
| consus-zip | **147** | 176 | 171 | 134 | 229 | 27 | 402 |
| omnizip | **113** | 108 | 107 | 93 | 145 | 30 | 445 |
| unzipper | - | fails | fails | fails | fails | 4.7 | 2028 |

## Unzip in memory, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible |
|---|---:|---:|---:|---:|---:|---:|---:|
| rawzip+libdeflater+rayon | **2554** | 2077 | 4707 | 636 | 3257 | 385 | 35550 |
| lzip-parallel | **844** | 1350 | 677 | 430 | 2498 | 216 | 1703 |
| piz+rayon | **826** | 1212 | 1266 | 238 | 1849 | 18 | 26426 |

## Zip in memory, deflate level 6, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| zip[zlib-ng] | **51** | 66 | 73 | 58 | 86 | 17 | 42 | 32.5% |
| zip | **49** | 66 | 68 | 55 | 78 | 16 | 45 | 32.5% |
| arcforge-zip | **48** | 64 | 69 | 56 | 79 | 15 | 43 | 32.5% |
| rawzip+flate2[zlib-rs] | **41** | 66 | 68 | 56 | 80 | 5.0 | 44 | 32.5% |
| ldeflate[1 worker] | **33** | 27 | 39 | 21 | 55 | 24 | 45 | 32.3% |
| oxiarc-archive | **31** | 29 | 40 | 23 | 61 | 12 | 42 | 32.2% |
| zip[miniz_oxide] | **28** | 27 | 41 | 23 | 42 | 13 | 34 | 32.1% |
| zipcore | **27** | 26 | 40 | 22 | 40 | 13 | 34 | 32.1% |
| async-deflate-zip | **26** | 27 | 40 | 21 | 40 | 11 | 35 | 32.1% |
| async_zip | **26** | 25 | 40 | 23 | 40 | 11 | 34 | 32.1% |
| astral_async_zip | **26** | 26 | 40 | 21 | 40 | 11 | 35 | 32.1% |
| eazip | **24** | 26 | 39 | 21 | 39 | 7.5 | 33 | 32.1% |
| s-zip | **24** | 26 | 40 | 22 | 41 | 5.7 | 33 | 32.1% |
| consus-zip | **23** | 25 | 35 | 22 | 38 | 7.6 | 31 | 32.1% |
| omnizip | **19** | 20 | 27 | 16 | 39 | 6.6 | 24 | 32.2% |

## Zip in memory, deflate level 6, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| ldeflate | **232** | 255 | 292 | 183 | 468 | 111 | 222 | 32.3% |
| zip[zlib-ng]+rayon | **145** | 233 | 511 | 55 | 288 | 25 | 198 | 32.5% |
| zip+rayon | **134** | 214 | 456 | 54 | 269 | 20 | 206 | 32.5% |
| arcforge-zip+rayon | **132** | 214 | 467 | 54 | 250 | 19 | 209 | 32.5% |
| mtzip | **72** | 84 | 340 | 21 | 135 | 10 | 167 | 32.1% |
| zip[miniz_oxide]+rayon | **70** | 87 | 274 | 22 | 136 | 10 | 166 | 32.1% |
| omnizip+parallel(16) | **60** | 62 | 129 | 16 | 127 | 29 | 98 | 32.2% |

## Unzip to disk, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible |
|---|---:|---:|---:|---:|---:|---:|---:|
| exarch-core | **113** | 430 | 20 | 328 | 844 | 0.7 | 1279 |
| zip[zlib-ng] | **102** | 419 | 19 | 319 | 860 | 0.4 | 1275 |
| zip | **97** | 358 | 21 | 286 | 694 | 0.4 | 1376 |
| arcforge-zip | **93** | 341 | 18 | 271 | 688 | 0.4 | 1338 |
| zip[miniz_oxide] | **84** | 295 | 18 | 207 | 529 | 0.4 | 1387 |
| zip-codec | **80** | 233 | 29 | 200 | 472 | 1.2 | 350 |
| ripunzip[single] | **73** | 268 | 14 | 229 | 370 | 0.8 | 604 |
| s-zip | **73** | 183 | 26 | 157 | 295 | 0.7 | 998 |
| eazip | **68** | 226 | 16 | 164 | 384 | 0.7 | 594 |
| safe_unzip | **64** | 248 | 13 | 184 | 391 | 0.5 | 620 |
| zipcore | **57** | 250 | 12 | 178 | 417 | 0.3 | 480 |
| unzip | **48** | 163 | 17 | 127 | 222 | 0.7 | 222 |

## Unzip to disk, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible |
|---|---:|---:|---:|---:|---:|---:|---:|
| ripzip | **302** | 1473 | 113 | 406 | 2660 | 1.8 | 2420 |
| zip[zlib-ng]+rayon | **253** | 1322 | 43 | 335 | 2597 | 1.2 | 4320 |
| zip+rayon | **244** | 1155 | 60 | 285 | 1838 | 1.3 | 4376 |
| arcforge-zip+rayon | **204** | 1172 | 20 | 278 | 1896 | 1.3 | 4310 |
| piz+rayon | **185** | 784 | 67 | 183 | 1180 | 2.7 | 1330 |
| zip[miniz_oxide]+rayon | **184** | 975 | 39 | 207 | 1490 | 1.3 | 2595 |
| eazip+parallel | **143** | 661 | 57 | 172 | 1159 | 2.4 | 473 |
| ripunzip | **107** | 670 | 23 | 215 | 1057 | 1.6 | 276 |

## Zip from disk, deflate level 6, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| zip-codec | **35** | 61 | 50 | 51 | 72 | 3.8 | 40 | 32.5% |
| zip[zlib-ng] | **34** | 62 | 52 | 52 | 84 | 3.0 | 38 | 32.5% |
| arcforge-zip | **34** | 62 | 53 | 55 | 73 | 2.9 | 40 | 32.5% |
| zip | **34** | 63 | 53 | 52 | 76 | 2.7 | 43 | 32.5% |
| exarch-core | **32** | 63 | 48 | 56 | 81 | 2.0 | 42 | 32.5% |
| zip[miniz_oxide] | **20** | 25 | 33 | 21 | 39 | 2.8 | 32 | 32.1% |
| fbz[1 thread] | **19** | 31 | 27 | 22 | 38 | 1.9 | 40 | 32.5% |

## Zip from disk, deflate level 6, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| zip[zlib-ng]+rayon | **119** | 225 | 356 | 54 | 272 | 13 | 194 | 32.5% |
| zip+rayon | **111** | 204 | 350 | 53 | 253 | 10 | 197 | 32.5% |
| arcforge-zip+rayon | **109** | 215 | 352 | 52 | 254 | 8.8 | 193 | 32.5% |
| ripzip | **108** | 216 | 253 | 53 | 237 | 15 | 158 | 32.5% |
| fbz | **71** | 111 | 65 | 192 | 132 | 4.0 | 167 | 32.5% |
| mtzip | **70** | 81 | 280 | 21 | 137 | 11 | 164 | 32.1% |
| zip[miniz_oxide]+rayon | **68** | 84 | 235 | 22 | 136 | 10 | 161 | 32.1% |
| zip-codec+parallelism(16) | **38** | 61 | 65 | 53 | 72 | 4.7 | 41 | 32.5% |
| s-zip+parallel(16) | **22** | 67 | 25 | 16 | 124 | 0.3 | 115 | 32.1% |

## Failures

- `unzipper` read enwik8: error: Decompression failed
- `unzipper` read logs: error: Decompression failed
- `unzipper` read silesia: error: Decompression failed
- `unzipper` read source: error: Decompression failed

## Noise

Median interquartile range / median over 524 cases: 6%. Widest:

- 283% extract zip+rayon incompressible
- 170% extract zip[miniz_oxide]+rayon incompressible
- 141% extract ripzip source
- 134% extract ripunzip source
- 116% extract eazip+parallel source
- 112% extract ripzip incompressible
- 92% extract zip[zlib-ng]+rayon source
- 88% extract s-zip silesia
- 77% extract ripzip tiny
- 77% extract eazip source

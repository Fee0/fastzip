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
| zip[zlib-ng]+rayon | **145** | 233 | 511 | 55 | 288 | 25 | 198 | 32.5% |
| zip+rayon | **134** | 214 | 456 | 54 | 269 | 20 | 206 | 32.5% |
| arcforge-zip+rayon | **132** | 214 | 467 | 54 | 250 | 19 | 209 | 32.5% |
| mtzip | **72** | 84 | 340 | 21 | 135 | 10 | 167 | 32.1% |
| zip[miniz_oxide]+rayon | **70** | 87 | 274 | 22 | 136 | 10 | 166 | 32.1% |
| omnizip+parallel(16) | **60** | 62 | 129 | 16 | 127 | 29 | 98 | 32.2% |

## Unzip to disk, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible |
|---|---:|---:|---:|---:|---:|---:|---:|
| exarch-core | **106** | 414 | 21 | 359 | 837 | 0.4 | 1354 |
| zip[zlib-ng] | **96** | 393 | 17 | 333 | 867 | 0.3 | 1413 |
| zip | **89** | 357 | 16 | 274 | 698 | 0.4 | 1297 |
| arcforge-zip | **87** | 357 | 15 | 261 | 703 | 0.3 | 1409 |
| zip[miniz_oxide] | **78** | 284 | 15 | 219 | 559 | 0.3 | 1360 |
| s-zip | **65** | 212 | 19 | 156 | 308 | 0.4 | 1042 |
| zip-codec | **63** | 239 | 23 | 164 | 383 | 0.5 | 406 |
| ripunzip[single] | **63** | 264 | 13 | 212 | 350 | 0.4 | 584 |
| eazip | **60** | 212 | 13 | 170 | 417 | 0.4 | 644 |
| safe_unzip | **58** | 228 | 12 | 220 | 376 | 0.4 | 438 |
| zipcore | **57** | 246 | 13 | 167 | 409 | 0.3 | 522 |
| unzip | **41** | 165 | 13 | 123 | 221 | 0.4 | 241 |

## Unzip to disk, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible |
|---|---:|---:|---:|---:|---:|---:|---:|
| ripzip | **209** | 1444 | 35 | 403 | 2736 | 0.5 | 2811 |
| zip[zlib-ng]+rayon | **194** | 1243 | 25 | 323 | 2663 | 0.5 | 4326 |
| arcforge-zip+rayon | **178** | 1119 | 24 | 275 | 2189 | 0.5 | 4196 |
| zip+rayon | **165** | 1116 | 20 | 265 | 1992 | 0.5 | 3733 |
| zip[miniz_oxide]+rayon | **156** | 933 | 25 | 205 | 1609 | 0.5 | 4073 |
| piz+rayon | **110** | 778 | 23 | 173 | 1085 | 0.5 | 941 |
| eazip+parallel | **98** | 698 | 27 | 170 | 1009 | 0.6 | 499 |
| ripunzip | **81** | 719 | 14 | 187 | 1128 | 0.4 | 312 |

## Zip from disk, deflate level 6, single-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| zip[zlib-ng] | **34** | 63 | 54 | 54 | 83 | 2.6 | 39 | 32.5% |
| zip | **34** | 64 | 52 | 55 | 76 | 2.6 | 42 | 32.5% |
| arcforge-zip | **33** | 63 | 51 | 51 | 74 | 2.7 | 41 | 32.5% |
| zip-codec | **33** | 62 | 44 | 51 | 68 | 3.1 | 41 | 32.5% |
| exarch-core | **33** | 66 | 49 | 56 | 82 | 1.9 | 43 | 32.5% |
| zip[miniz_oxide] | **20** | 26 | 33 | 22 | 40 | 2.7 | 33 | 32.1% |
| fbz[1 thread] | **19** | 30 | 27 | 21 | 39 | 1.7 | 38 | 32.5% |

## Zip from disk, deflate level 6, multi-threaded

| Library | Geomean | silesia | source | enwik8 | logs | tiny | incompressible | Silesia size |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| zip[zlib-ng]+rayon | **115** | 185 | 383 | 54 | 270 | 12 | 188 | 32.5% |
| zip+rayon | **111** | 222 | 321 | 53 | 251 | 10 | 195 | 32.5% |
| arcforge-zip+rayon | **109** | 211 | 342 | 51 | 239 | 9.9 | 196 | 32.5% |
| ripzip | **108** | 216 | 290 | 52 | 236 | 13 | 157 | 32.5% |
| fbz | **71** | 112 | 63 | 222 | 127 | 3.7 | 179 | 32.5% |
| mtzip | **69** | 80 | 286 | 21 | 136 | 10 | 160 | 32.1% |
| zip[miniz_oxide]+rayon | **63** | 84 | 194 | 21 | 135 | 8.6 | 155 | 32.1% |
| zip-codec+parallelism(16) | **36** | 60 | 59 | 53 | 70 | 3.8 | 41 | 32.5% |
| s-zip+parallel(16) | **22** | 67 | 24 | 16 | 131 | 0.3 | 112 | 32.1% |

## Failures

- `unzipper` read enwik8: error: Decompression failed
- `unzipper` read logs: error: Decompression failed
- `unzipper` read silesia: error: Decompression failed
- `unzipper` read source: error: Decompression failed

## Noise

Median interquartile range / median over 512 cases: 6%. Widest:

- 371% create ripzip incompressible
- 273% extract zip+rayon incompressible
- 62% extract ripunzip[single] source
- 59% extract safe_unzip source
- 53% extract piz+rayon source
- 51% extract eazip source
- 51% extract zip incompressible
- 50% extract zipcore source
- 49% extract ripunzip tiny
- 47% extract zip[miniz_oxide] incompressible

# The places the site's game is cooked with, compiled with and ships, with
# commas. game.sh and build.sh both read this, so a place is added to the site
# by adding its name here; `ASHLAR_PLACES` in the environment overrides it for
# one run. The settlement's files are at the asset root and any other place's
# are under a directory of its name.
#
# GitHub Pages holds a site to 1 GB, and the places are most of this one.
# On 2026-11-30, block-compressed and with the people's maps at half size, the
# settlement was 150 MB, the station 70 MB and the metropolis 121 MB (world 29,
# maps 20, people 73), and the whole site 816 MB.
places="${ASHLAR_PLACES:-settlement,station,metropolis}"

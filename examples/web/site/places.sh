# The places the site's game is cooked with, compiled with and ships, with
# commas. game.sh and build.sh both read this, so a place is added to the site
# by adding its name here; `ASHLAR_PLACES` in the environment overrides it for
# one run. The settlement's files are at the asset root and any other place's
# are under a directory of its name.
#
# The metropolis is not in the list yet. On 2026-11-29 its block-compressed
# files were 107 MB with the people's maps at half size (world 24, maps 19,
# people 64), and the site without it was 802 MB, so with it the site is about
# 910 MB of GitHub Pages' 1 GB.
places="${ASHLAR_PLACES:-settlement,station}"

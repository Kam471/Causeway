// Original vector scenery. Keep the landscape mounted between cards, so
// the camera can follow the same bridge during the short introduction.
// All coordinates are artwork in this viewport. No game or network assets.
function tower(x: number, top: number, w: number, light: boolean): string {
  const height = 403 - top
  const windows = Array.from({ length: Math.max(0, Math.floor(height / 8) - 2) }, (_, i) =>
    (i + x) % 5 === 1 ? '' :
      `<path d="M${x + 3} ${top + 9 + i * 8}h${w * .58}" stroke="${(x + i) % 4 ? '#e58799' : '#ffd799'}" opacity="${i % 3 ? .34 : .82}" stroke-dasharray="${i % 2 ? '3 2 2 4' : '6 3'}" stroke-width="2"/>`,
  ).join('')
  return `<path fill="${light ? '#59456f' : '#2c325f'}" d="M${x} 403V${top}h${w}V403Z"/>
    <path fill="#171f45" opacity=".5" d="M${x + w * .7} 403V${top}h${w * .3}V403Z"/>${windows}
    <path stroke="#ffb097" d="M${x} ${top}h${w}"/>`
}

function palm(x: number, y: number, k: number, bend: number): string {
  // Individual fronds have a curved spine and tapering leaves.
  const leaf = (dir: number, angle: number, size: number) => {
    let cuts = ''
    for (let i = 0; i < 21; i++) {
      const t = (i + 1) / 23
      const a = 122 * t
      const b = 128 * t * t - 102 * t
      const n = Math.sin(Math.PI * t) * 23 + 4
      cuts += `M${a.toFixed(1)} ${b.toFixed(1)}q5 3 ${(10 + t * 5).toFixed(1)} ${n.toFixed(1)}q-5 -8 -8 0Z`
    }
    return `<g transform="scale(${dir} 1) rotate(${angle}) scale(${size})"><path d="M0 2Q63 -67 124 28Q59 -58 3 8Z${cuts}"/></g>`
  }
  return `<g transform="translate(${x} ${y}) scale(${k})" fill="#0c1833">
    <path d="M-4 0Q${bend} 111 ${bend * .7 - 11} 255h24Q${bend + 7} 113 4 0Z"/>
    ${leaf(1,-44,.67)}${leaf(-1,-36,.84)}${leaf(1,-13,1.13)}${leaf(-1,-6,1.02)}
    ${leaf(1,10,.85)}${leaf(-1,19,1.21)}${leaf(1,40,.71)}${leaf(-1,63,.62)}${leaf(1,76,.41)}
  </g>`
}

export function shoreline(): string {
  const district = [[482,379,30],[517,346,33],[540,372,38],[570,332,18],[591,350,24],[617,308,30],
    [650,340,21],[674,297,17],[694,350,45],[738,330,12],[756,363,30],[789,351,15],[807,377,11],[822,367,15],
    [846,385,26],[875,380,45],[944,365,22],[964,336,17],[982,319,31],[1012,351,28],[1034,308,28],
    [1066,336,25],[1092,282,36],[1134,350,36],[1162,326,24],[1187,285,42]]
  const blocks = district.map(([x,y,w],i) => tower(x,y,w,i % 3 === 0)).join('')
  let seed = 124
  const sample = () => (seed = seed * 16807 % 2147483647) / 2147483647
  const stars = Array.from({length: 48}, () =>
    `<circle cx="${Math.floor(1200 * sample())}" cy="${Math.floor(220 * sample())}" r="${sample() + .25}" opacity="${sample() * .6 + .25}"/>`,
  ).join('')
  const glints = Array.from({length: 135}, (_, i) => {
    const y = 410 + i * 1.42
    const x = 875 + (sample() - .5) * (135 + 2.7 * i)
    return `M${Math.floor(x)} ${y.toFixed(1)}h${Math.floor(6 + sample() * (17 + i / 3))}`
  }).join('')
  const piers = Array.from({length: 12}, (_, i) => {
    const t = i / 12
    const x = 21 + 846 * (1 - (1 - t) ** 1.7)
    const y = 409 + (1 - t) ** 2 * 62
    const w = 27 * (1 - t) + 3
    return `<path d="M${x} ${y - 12}h${w * 2}l${-w * .64} ${w * .87}v${4 * w}h${-w * .72}v${-4 * w}Z"/>`
  }).join('')
  return `<svg class="coast-view" viewBox="0 0 1200 660" preserveAspectRatio="xMidYMid slice" aria-hidden="true" focusable="false" xmlns="http://www.w3.org/2000/svg">
  <defs>
   <linearGradient id="bay-sky" x2="0" y2="1"><stop stop-color="#111938"/><stop offset=".26" stop-color="#544f91"/><stop offset=".68" stop-color="#e66d83"/><stop offset=".87" stop-color="#ffa47e"/><stop offset="1" stop-color="#ffcd8c"/></linearGradient>
   <linearGradient id="bay-sea" x2=".1" y2="1"><stop stop-color="#ba627e"/><stop offset=".27" stop-color="#554576"/><stop offset=".56" stop-color="#243262"/><stop offset="1" stop-color="#101a36"/></linearGradient>
   <linearGradient id="bay-sun" x2="0" y2="1"><stop stop-color="#fff3af"/><stop offset=".53" stop-color="#ffca86"/><stop offset="1" stop-color="#ff906c"/></linearGradient>
   <linearGradient id="bay-veil" x2="1" y2=".18"><stop stop-color="#101a38" stop-opacity=".96"/><stop offset=".27" stop-color="#192047" stop-opacity=".8"/><stop offset=".65" stop-color="#2f2052" stop-opacity="0"/></linearGradient>
   <linearGradient id="bay-shade" x2="0" y2="1"><stop stop-color="#0d1832" stop-opacity="0"/><stop offset="1" stop-color="#0d1832"/></linearGradient>
   <radialGradient id="bay-glow"><stop stop-color="#ffdb8b" stop-opacity=".86"/><stop offset="1" stop-color="#ff957a" stop-opacity="0"/></radialGradient>
   <clipPath id="bay-sun-sections"><path d="M700 65h340v187H700ZM700 256h340v19H700ZM700 281h340v16H700ZM700 305h340v14H700ZM700 328h340v11H700ZM700 350h340v9H700ZM700 369h340v7H700Z"/></clipPath>
  </defs>
  <path fill="url(#bay-sky)" d="M0 0h1200v410H0Z"/>
  <g fill="#fff7d3">${stars}</g>
  <circle cx="870" cy="304" r="325" fill="url(#bay-glow)"/>
  <g clip-path="url(#bay-sun-sections)"><circle class="cw-sunrise" cx="870" cy="278" r="131" fill="url(#bay-sun)"/></g>
  <g fill="#ffd29d" opacity=".48"><path d="M492 250l226 -9 66 8 -37 2ZM921 219l142 -11 147 10ZM979 239l169 -6 -27 6ZM550 266l163 -3 -25 4Z"/></g>
  <g transform="translate(56 -32)" stroke="#342e56" fill="none" stroke-width="2.8" stroke-linecap="round"><path d="M686 173q10 -6 18 1q4 -10 17 -11M656 151q5 -2 11 1q2 -6 9 -8M738 188q5 -2 10 1q4 -5 9 -5"/></g>
  <path fill="#a35c81" d="M250 405V333h111v31h36v-23h16v-21h39v29h16v-39h9v32h16v-49h22v44h19v-11h34v36h41v-16h43v-8h63v24h72v17h25v-12h112v-9h23v-46h26v23h32v-49h55v55h17v-28h78v90Z"/>
  <g class="cw-skyline">${blocks}<path stroke="#2c325f" stroke-width="2" d="M682 303v-31M1104 290v-33M1042 310v-20M629 311v-21"/>
  <path stroke="#ffebe0" stroke-width="3" d="M682 274v-3M1104 257v-3M1042 290v-3M629 290v-3"/></g>
  <path fill="#29274f" d="M0 388l187 -35 230 34 100 -8 270 13 110 11 177 -25 126 -14v47H0Z"/>
  <path fill="url(#bay-sea)" d="M0 405h1200v255H0Z"/>
  <path stroke="#ffb897" stroke-width="1.6" opacity=".7" d="${glints}"/>
  <path stroke="#ffbf96" stroke-width="2" stroke-dasharray="1 8 5 7 13 2 1 18 4 3 9 7" d="M30 404H1170"/>
  <g fill="#171e41">${piers}</g>
  <path fill="#101a38" d="M-8 436C353 409 636 391 907 402L903 410C598 409 340 437 -8 529Z"/>
  <path fill="#34315d" d="M-8 440C287 415 675 387 900 403C639 398 245 435 -8 503Z"/>
  <path stroke="#ea7d8a" stroke-width="3" d="M-5 443Q583 386 879 401" fill="none"/>
  <path stroke="#fdaf8c" stroke-width="2" d="M-5 479Q469 386 880 403" fill="none"/>
  <path class="cw-taillights" stroke="#fff6d1" stroke-width="3" stroke-dasharray="3 10 22 9 1 7 1 23 48 2 40 21" d="M-5 471Q469 386 880 403" fill="none"/>
  <path fill="#211f45" d="M530 416l4 -161 7 -18 7 18 5 159Zm204 -15 2 -85 4 -7 3 6 3 86Z"/>
  <path stroke="#343159" stroke-width="1.5" d="M221 426L541 256 704 401M316 418L541 278 666 401M392 406L541 299 634 401M452 405L541 322 600 402M627 402L739 316 848 403M672 401L739 338 819 402" fill="none"/>
  <path fill="url(#bay-veil)" d="M0 0h1200v660H0Z"/>
  <path fill="url(#bay-shade)" d="M0 358h1200v304H0Z"/>
  <g class="cw-grove">${palm(1167,176,1.7,-35)}${palm(1094,325,.87,66)}${palm(13,414,.73,-38)}
    <path d="M0 517Q79 493 195 538L461 617L858 560Q1039 510 1200 464V660H0Z" fill="#0c1833"/>
  </g></svg>`
}

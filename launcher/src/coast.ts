// Original, static waterfront illustration. Build it once for the persistent window header.
// The left bank stays dark for the title. The skyline and road scale as a single composition.
function waterfront(): string {
  let seed = 37
  const random = () => (seed = seed * 16807 % 2147483647) / 2147483647
  const repeat = (n: number, draw: (i: number) => string) => Array.from({ length: n }, (_, i) => draw(i)).join('')
  const towers = (start: number, count: number, far: boolean) => {
    let x = start
    return repeat(count, () => {
      const w = Math.floor(9 + random() * 24)
      const h = Math.floor((far ? 12 : 20) + random() * (far ? 48 : 104) * (x < 790 ? .49 : 1))
      const y = 204 - h
      x += w + Math.floor(random() * 8)
      const windows = repeat(Math.floor(h / 6), i =>
        repeat(Math.floor((w - 3) / 5), j => random() < .45 ? '' :
          `<path d="M${j * 5 + 2} ${i * 6 + 4}h3" stroke="${random() < .45 ? '#ffb592' : '#9ce2ef'}" opacity="${random().toFixed(1)}"/>`))
      return `<g transform="translate(${x} ${y})">
        ${h > 65 ? '<path d="M3 0v-7h7v-11h1v11h4v7"/><circle cx="10" cy="-18" r="1.3" fill="#ff9388"/>' : ''}
        <rect width="${w}" height="${h + 1}"/>
        <path d="M0 0h${w}v3H4v${h - 3}H0Z" fill="${far ? '#ec8799' : '#925f94'}"/>
        ${far ? '' : windows}</g>`
    })
  }
  const palm = `<g id="coast-palm" fill="#0c1730">
    <path d="M-17 159Q-29 53 1 -2Q-19 57 -4 159Z"/>
    ${repeat(9, i => `<g transform="rotate(${-43 + i * 16}) scale(${i % 2 ? -1 : 1} 1)">
      <path d="M0 0Q36 -36 76 5Q53 -8 43 -7L47 -3L31 -8L33 -5L22 -6Z"/>
      ${repeat(16,j => `<path d="M${j * 4 + 6} ${Math.round(-13 * Math.sin(j / 16 * Math.PI) - 2)}q10 3 ${9 + random() * 6} ${6 + random() * 12}l-12 -12Z"/>`)}
    </g>`)}
  </g>`
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1120 320" preserveAspectRatio="xMaxYMid slice" aria-hidden="true" focusable="false">
    <defs>
      <linearGradient id="coast-sky" x2="0" y2="1">
        <stop stop-color="#292858"/><stop offset=".32" stop-color="#98569b"/>
        <stop offset=".52" stop-color="#fc8290"/><stop offset=".65" stop-color="#ffc584"/>
      </linearGradient>
      <linearGradient id="coast-sea" x2="0" y2="1">
        <stop stop-color="#ab628a"/><stop offset=".29" stop-color="#484780"/><stop offset="1" stop-color="#0d2740"/>
      </linearGradient>
      <radialGradient id="coast-glow"><stop stop-color="#ffbd71"/><stop offset="1" stop-color="#ff995f" stop-opacity="0"/></radialGradient>
      <linearGradient id="coast-fade"><stop stop-color="#101728"/><stop offset=".28" stop-color="#101728" stop-opacity=".95"/><stop offset=".63" stop-color="#101728" stop-opacity="0"/></linearGradient>
      ${palm}
    </defs>
    <path fill="url(#coast-sky)" d="M0 0h1120v320H0z"/>
    <circle cx="732" cy="153" r="182" fill="url(#coast-glow)"/>
    <circle cx="732" cy="153" r="56" fill="#ffe6a0"/>
    <path fill="#ffd49f" opacity=".55" d="M472 118l110 -6 18 -5 64 6 98 6zM667 138l124 -5 39 -6 102 10zM870 70l78 -5 20 -7 98 10Z"/>
    <path fill="#fa968c" d="M646 163h146l-127 3zM648 172h164l-130 5z"/>
    <g fill="#995686">${towers(360,34,true)}</g>
    <g fill="#28244e">${towers(395,10,false)}${towers(777,15,false)}</g>
    <path fill="url(#coast-sea)" d="M0 203h1120v117H0z"/>
    ${repeat(155,i => {
      const t = random()
      const x = i < 62 ? 730 + (random() - .5) * (68 + t * 100) : 350 + random() * 760
      return `<path d="M${Math.round(x)} ${Math.round(205 + t * 114)}h${Math.round(2 + random() * 33)}" stroke="${i < 62 ? '#ffcb9b' : '#ed9bb3'}" stroke-width="${1 + t}" opacity="${(.75 - t * .58).toFixed(2)}"/>`
    })}
    <g fill="none" stroke="#24204b" stroke-width="1.8"><path d="M615 78q8 -2 12 4q3 -8 11 -9M658 56q5 0 9 3q3 -6 8 -7M641 88q5 0 7 3q2 -5 8 -6"/></g>
    <g fill="#111b38">
      ${repeat(12, i => {
        const t = i / 12
        return `<path transform="translate(${900 - t * t * 510} ${204 + t * t * 92}) scale(${.15 + t * 1.2})" d="M-22 0h44L8 14v48H-8V14Z"/>`
      })}
      <path d="M110 320C630 175 759 238 928 195C793 246 639 196 424 320Z"/>
    </g>
    <path fill="none" stroke="#fca28e" stroke-width="3" d="M110 320C630 175 759 238 928 195"/>
    <path fill="none" stroke="#ffd392" stroke-width="2" d="M259 320C630 186 759 238 928 195"/>
    ${repeat(12,i => {
      const t=i/12
      return `<g transform="translate(${842 - t*t*540} ${210 + t*t*61}) scale(${.2+t})"><path d="M0 0v-40q0 -5 10 -5" fill="none" stroke="#1d2042" stroke-width="2"/><path d="M5 -45h9" stroke="#ffdf9d" stroke-width="3"/></g>`
    })}
    <path d="M795 320q69 -56 166 -62l75 -18 84 -5v85Z" fill="#101930"/>
    <use href="#coast-palm" transform="translate(1023 78) scale(1.6)"/>
    <use href="#coast-palm" transform="translate(956 153) scale(.83)"/>
    <use href="#coast-palm" transform="translate(1113 121) scale(-1.18 1.18)"/>
    <path fill="url(#coast-fade)" d="M0 0h1120v320H0z"/>
  </svg>`
}

// Decode as a single image so its many light and window shapes stay out of the UI tree.
export const coastArt = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(waterfront())

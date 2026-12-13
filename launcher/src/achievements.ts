/* the 55 gta vi achievements: names, descriptions, gamerscore and which are hidden, as listed publicly
 * (gta.wiki and gamesfuze, checked by vicestation on 2026-12-09; list taken from vicestation's
 * shared/achievements.ts, nicknrss, gpl-3.0). no official icons: causeway draws its own. */

export interface Achievement {
  id: string
  name: string
  description: string
  gamerscore: number
  tier: 'platinum' | 'gold' | 'silver' | 'bronze'
  hidden: boolean
  mythic?: boolean
}

export const ACHIEVEMENTS: Achievement[] = [
  { id: 'vice-got-a-price', name: 'Vice Got a Price!', description: 'Congratulations! You\'re a Leonida Legend.', gamerscore: 0, tier: 'platinum', hidden: false, mythic: true },
  { id: 'just-like-paradise', name: 'Just Like Paradise', description: 'Complete Gone Fishing.', gamerscore: 5, tier: 'bronze', hidden: true },
  { id: 'paradise-lost', name: 'Paradise Lost', description: 'Complete Chapter 1.', gamerscore: 20, tier: 'bronze', hidden: true },
  { id: 't-s-ass-drug-money', name: 'T**s Ass Drug Money', description: 'Complete Chapter 2.', gamerscore: 20, tier: 'bronze', hidden: true },
  { id: 'vice-city-baby', name: 'Vice City, Baby!', description: 'Complete Chapter 3.', gamerscore: 20, tier: 'bronze', hidden: true },
  { id: 'top-of-the-world-ma', name: 'Top Of The World, Ma', description: 'Complete Chapter 4.', gamerscore: 20, tier: 'bronze', hidden: true },
  { id: 'you-gotta-know-when-to-get-off', name: 'You Gotta Know When to Get Off', description: 'Complete the final mission.', gamerscore: 50, tier: 'gold', hidden: true },
  { id: 'trust', name: 'Trust', description: 'Complete Breakfast Run.', gamerscore: 10, tier: 'bronze', hidden: true },
  { id: 'break-the-bank', name: 'Break the Bank', description: 'Complete The Cartel Heist.', gamerscore: 25, tier: 'bronze', hidden: true },
  { id: 'family-matters', name: 'Family Matters', description: 'Complete Child\'s Play.', gamerscore: 15, tier: 'bronze', hidden: true },
  { id: 'dwnfall', name: 'DWNFALL', description: 'Complete Headliners.', gamerscore: 15, tier: 'bronze', hidden: true },
  { id: 'hi-jacked', name: 'Hi-Jacked', description: 'Complete VCIA Takedown.', gamerscore: 25, tier: 'bronze', hidden: true },
  { id: 'snow-storm', name: 'Snow Storm', description: 'Complete Operation Savage Glory.', gamerscore: 25, tier: 'bronze', hidden: true },
  { id: 'a-long-road', name: 'A Long Road', description: 'Attain 100% Completion.', gamerscore: 100, tier: 'gold', hidden: false },
  { id: 'cunning-stunts', name: 'Cunning Stunts', description: 'Complete 250 Stunts.', gamerscore: 40, tier: 'silver', hidden: false },
  { id: 'master-of-none', name: 'Master of None', description: 'Try each type of activity once.', gamerscore: 20, tier: 'bronze', hidden: false },
  { id: 'the-shootist', name: 'The Shootist', description: 'Earn a gold medal in all Shooting Range challenges.', gamerscore: 40, tier: 'silver', hidden: false },
  { id: 'top-fun', name: 'Top Fun', description: 'Win a Top Fun Drone Race at every location.', gamerscore: 15, tier: 'bronze', hidden: false },
  { id: 'earn-cash-not-kudos', name: 'Earn Cash, Not Kudos', description: 'Win 20 different races.', gamerscore: 20, tier: 'bronze', hidden: false },
  { id: 'baited-my-tackle', name: 'Baited My Tackle', description: 'Beat Cal in a fishing challenge.', gamerscore: 10, tier: 'bronze', hidden: false },
  { id: 'stick-fiddler', name: 'Stick Fiddler', description: 'Complete an arcade game.', gamerscore: 10, tier: 'bronze', hidden: false },
  { id: 'road-to-rehabilitation', name: 'Road to Rehabilitation', description: 'Complete the final mission for Andy.', gamerscore: 15, tier: 'bronze', hidden: true },
  { id: 'this-was-no-boat-accident', name: 'This Was No Boat Accident', description: 'Complete the final mission for Kenton.', gamerscore: 15, tier: 'bronze', hidden: true },
  { id: 'the-lone-rider', name: 'The Lone Rider', description: 'Complete the final mission for Billy.', gamerscore: 15, tier: 'bronze', hidden: true },
  { id: 'strangers-freaks', name: 'Strangers & Freaks', description: 'Complete 8 mission strands for strangers across the state of Leonida.', gamerscore: 30, tier: 'silver', hidden: false },
  { id: 'supply-demand', name: 'Supply & Demand', description: 'Complete the final mission for Randy.', gamerscore: 20, tier: 'bronze', hidden: true },
  { id: 'spin-on-this', name: 'Spin On This!', description: 'Complete the final mission for Tyrone.', gamerscore: 15, tier: 'bronze', hidden: true },
  { id: 'positive-mental-attitude', name: 'Positive Mental Attitude', description: 'Meditate at every spot across Leonida.', gamerscore: 10, tier: 'bronze', hidden: false },
  { id: 'fair-game', name: 'Fair Game', description: 'Hunt a unique animal for Bret.', gamerscore: 15, tier: 'bronze', hidden: true },
  { id: 'dont-touch-my-deck', name: 'Don\'t Touch My Deck', description: 'Complete 3 Collectible Card Sets.', gamerscore: 30, tier: 'silver', hidden: false },
  { id: 'you-wainker', name: 'You WAiNKer!', description: 'WAiNK It at 100 locations.', gamerscore: 30, tier: 'silver', hidden: false },
  { id: 'one-last-thing', name: 'One Last Thing', description: 'Complete 50 Challenges.', gamerscore: 5, tier: 'bronze', hidden: false },
  { id: 'hot-together', name: 'Hot Together', description: 'Lose a 4 star Wanted Level with your partner and escape the heat.', gamerscore: 20, tier: 'bronze', hidden: false },
  { id: 'retail-therapy', name: 'Retail Therapy', description: 'Rob 3 shops back-to-back with your partner without losing your Wanted Level.', gamerscore: 20, tier: 'bronze', hidden: false },
  { id: 'whip-it-good', name: 'Whip It Good', description: 'Discover 100 vehicles.', gamerscore: 20, tier: 'bronze', hidden: false },
  { id: 'gunslinger', name: 'Gunslinger', description: 'Take down 5 enemies in a single use of Combat Focus.', gamerscore: 10, tier: 'bronze', hidden: false },
  { id: 'catch-me-if-you-can', name: 'Catch Me If You Can', description: 'Make an unscheduled departure at VCIA.', gamerscore: 10, tier: 'bronze', hidden: true },
  { id: 'challenging-tank', name: 'Challenging Tank', description: 'Kinda hot in these Rhinos.', gamerscore: 10, tier: 'bronze', hidden: true },
  { id: 'sneakthief', name: 'Sneakthief', description: 'Rob a jewelry store without being detected.', gamerscore: 10, tier: 'bronze', hidden: false },
  { id: 'maximum-withdrawal', name: 'Maximum Withdrawal', description: 'Rob 5 Bank Vaults and escape.', gamerscore: 40, tier: 'silver', hidden: false },
  { id: 'a-classic-blitz-play', name: 'A Classic Blitz Play', description: 'Rob an Armored Truck and escape.', gamerscore: 10, tier: 'bronze', hidden: false },
  { id: 'the-goodtime-state', name: 'The Goodtime State', description: 'Explore all of Leonida.', gamerscore: 20, tier: 'bronze', hidden: false },
  { id: 'pest-control', name: 'Pest Control', description: 'Rob an Illegal Operation belonging to each gang.', gamerscore: 20, tier: 'bronze', hidden: false },
  { id: 'in-the-beginning', name: 'In The Beginning...', description: 'Enjoy a cocktail with a view on Ocean Beach.', gamerscore: 5, tier: 'bronze', hidden: true },
  { id: 'capital-offense', name: 'Capital Offense', description: 'Smash your way out of a vehicle showroom in classic style.', gamerscore: 5, tier: 'bronze', hidden: true },
  { id: 'lets-go-bowling', name: 'Let\'s Go Bowling', description: 'Follow-through at the Kolt & Associates\' bowling alley.', gamerscore: 5, tier: 'bronze', hidden: true },
  { id: 'personal-best', name: 'Personal Best', description: 'A partnership with mass appeal.', gamerscore: 5, tier: 'bronze', hidden: true },
  { id: 'actions-speak-louder', name: 'Actions Speak Louder', description: 'Choices made (for better or worse).', gamerscore: 5, tier: 'bronze', hidden: true },
  { id: 'bad-luck-i-guess', name: 'Bad Luck, I Guess', description: 'Second time\'s the charm.', gamerscore: 5, tier: 'bronze', hidden: true },
  { id: 'the-truth-is-out-there', name: 'The Truth Is Out There', description: 'What the hell just happened?', gamerscore: 5, tier: 'bronze', hidden: true },
  { id: 'ten-pin', name: 'Ten Pin', description: 'Bowl \'em over with a melee drive-by.', gamerscore: 5, tier: 'bronze', hidden: true },
  { id: 'dime-on-the-dollar', name: 'Dime on the Dollar', description: 'Earn $250,000 laundering Marked Bills through your contacts.', gamerscore: 20, tier: 'bronze', hidden: false },
  { id: 'treat-yo-self', name: 'Treat Yo Self', description: 'Spend $100,000 across all shops.', gamerscore: 15, tier: 'bronze', hidden: false },
  { id: 'little-boxes', name: 'Little Boxes', description: 'Purchase all garage properties.', gamerscore: 15, tier: 'bronze', hidden: false },
  { id: 'on-the-spot', name: 'On the Spot', description: 'Register 10 vehicles to the Scooter Bros app.', gamerscore: 15, tier: 'bronze', hidden: false },
]

/* the game's numeric achievement ids (1..54) and the entry each one is. the game reports ids, and they are the
 * ids of the names list of Sumo1433/SumoNoir-Achievements (pack/achievements/names.en.tsv, gpl-3.0 as the owner
 * treats it; see CREDITS.md), matched to the entries above by name, ignoring case and punctuation. the mythic
 * entry has no game id: it unlocks when all the others are. */
export const GAME_IDS: Record<number, string> = {
  1: 'just-like-paradise',
  2: 'paradise-lost',
  3: 't-s-ass-drug-money',
  4: 'vice-city-baby',
  5: 'top-of-the-world-ma',
  6: 'you-gotta-know-when-to-get-off',
  7: 'trust',
  8: 'break-the-bank',
  9: 'family-matters',
  10: 'dwnfall',
  11: 'hi-jacked',
  12: 'snow-storm',
  13: 'a-long-road',
  14: 'cunning-stunts',
  15: 'master-of-none',
  16: 'the-shootist',
  17: 'top-fun',
  18: 'earn-cash-not-kudos',
  19: 'baited-my-tackle',
  20: 'stick-fiddler',
  21: 'road-to-rehabilitation',
  22: 'this-was-no-boat-accident',
  23: 'the-lone-rider',
  24: 'strangers-freaks',
  25: 'supply-demand',
  26: 'spin-on-this',
  27: 'positive-mental-attitude',
  28: 'fair-game',
  29: 'dont-touch-my-deck',
  30: 'you-wainker',
  31: 'one-last-thing',
  32: 'hot-together',
  33: 'retail-therapy',
  34: 'whip-it-good',
  35: 'gunslinger',
  36: 'catch-me-if-you-can',
  37: 'challenging-tank',
  38: 'sneakthief',
  39: 'maximum-withdrawal',
  40: 'a-classic-blitz-play',
  41: 'the-goodtime-state',
  42: 'pest-control',
  43: 'in-the-beginning',
  44: 'capital-offense',
  45: 'lets-go-bowling',
  46: 'personal-best',
  47: 'actions-speak-louder',
  48: 'bad-luck-i-guess',
  49: 'the-truth-is-out-there',
  50: 'ten-pin',
  51: 'dime-on-the-dollar',
  52: 'treat-yo-self',
  53: 'little-boxes',
  54: 'on-the-spot',
}

/** the entry of a game id, when it is one of the 54 known ones */
export const entryOfGameId = (gameId: number | string): string | undefined => GAME_IDS[Number(gameId)]

/** the game id of an entry (the picture file number), when it has one */
export const gameIdOfEntry = (id: string): number | undefined => {
  for (const [n, slug] of Object.entries(GAME_IDS)) if (slug === id) return Number(n)
  return undefined
}

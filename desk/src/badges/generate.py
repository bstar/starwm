"""Run with the unpacked @tabler/icons 3.34.1 directory. Requires librsvg and ImageMagick."""
from pathlib import Path
import subprocess,sys,re
out=Path(__file__).parent
src=Path(sys.argv[1])/'icons/outline'
original={
'brain':'M12 5C12 1 6 1 6 6C3 6 2 10 4 12C1 14 3 18 6 18C6 23 12 23 12 19V5C12 1 18 1 18 6C21 6 22 10 20 12C23 14 21 18 18 18C18 23 12 23 12 19M6 6Q6 9 9 9M18 6Q18 9 15 9M6 18Q6 15 9 15M18 18Q18 15 15 15M12 12H9M20 12H18',
'starflux-f':'M4 20V4H18A2 2 0 0 1 18 8H8V12H15A2 2 0 0 1 15 16H8V20',
'starflux':'M9 6L3 12L9 18M15 6L21 12L15 18M14 3L10 21',
'starport':'M4 18V6L12 2L20 6V18L12 22ZM8 15L12 8L16 15L12 13Z',
'starfold':'M3 6H10L12 8H21V19H3ZM6 11H18M6 14H12',
'staramp':'M3 10V14M7 6V18M11 3V21M15 8V16M19 5V19M22 11V13',
'starmail':'M3 7V19H21V7L12 14ZM4 5H12M17 3V7M15 5H19',
'starweather':'M7 19A4 4 0 0 1 7 11A6 6 0 0 1 18 13A3 3 0 0 1 18 19ZM5 3V7M3 5H7',
'starmessages':'M3 4H21V17H10L5 21V17H3ZM7 9H17M7 12H13',
'starcord':'M5 7Q12 2 19 7L22 17L17 20L15 17H9L7 20L2 17ZM9 11V13M15 11V13',
'signal':'M4 15A9 9 0 1 1 9 20L3 21ZM7 11A5 5 0 1 0 17 11A5 5 0 1 0 7 11',
'claude':'M12 3V21M3 12H21M5 5L19 19M5 19L19 5M8 4L16 20M4 8L20 16M4 16L20 8M8 20L16 4',
'gemini':'M12 2Q13 11 22 12Q13 13 12 22Q11 13 2 12Q11 11 12 2Z',
'proton-mail':'M3 7L12 14L21 7V19H6Q3 19 3 16ZM3 4L12 11L21 4',
'battle-net':'M4 9Q19 1 17 15T4 9ZM15 3Q25 14 11 17T15 3ZM20 16Q6 25 7 10T20 16Z',
'playtronics':'M4 20V4H15Q21 4 21 10T15 16H11M8 20V8H15Q18 10 15 12H12',
}
social='whatsapp discord x instagram facebook telegram bluesky reddit linkedin tiktok threads youtube twitch slack messenger twitter snapchat mastodon pinterest wechat line matrix skype zoom teams tumblr vk weibo badoo bumble tinder grindr meetup medium substack kick bilibili blogger flickr dribbble behance deviantart patreon vimeo rumble zulip qq foursquare meta linktree disqus cohost ok-ru spacehey ao3'.split()
first='gmail spotify steam github chrome firefox openai google-drive notion vscode apple android windows google-maps netflix dropbox blender figma amazon google youtube-kids xbox docker gitlab edge safari soundcloud vlc visual-studio paypal trello'.split()
groups=[['starflux-f','starflux','starfold','starport','staramp','starmail','starweather','starmessages','starcord','playtronics'],['signal']+['brand-'+i for i in social],['claude','gemini','proton-mail','battle-net']+['brand-'+i for i in first]+sorted(i.stem for i in src.glob('brand-*.svg') if i.stem[6:] not in first+social)]
for group in [
'terminal-2 code folder mail messages calendar clock search browser world device-desktop laptop phone printer camera video headphones microphone notebook files archive paperclip bookmark bell settings toolbox calculator compass map route plane car bike bus ship train building warehouse home briefcase shopping-cart basket credit-card cash coin wallet chart-line chart-bar database server cloud lock key shield fingerprint password wifi bluetooth satellite antenna radio cpu keyboard mouse command git-branch stack package box hexagon cube puzzle grid-dots layout-dashboard window apps edit pencil brush palette photo scissors ruler hammer tools plug battery power bolt bulb eye scan qrcode download upload link send inbox trash filter adjustments heart-rate-monitor medical-cross pill language translate book news school certificate clipboard-list target flag alarm alarm-clock hourglass calendar-event calendar-week list-check checks checklist',
'device-gamepad-2 dice-5 chess-knight cards pokeball ghost alien rocket planet ufo robot skull sword swords shield-star crown trophy medal diamond crystal-ball wand sparkles star heart flame confetti balloon gift cake pizza coffee beer glass cocktail ice-cream cookie music guitar-pick vinyl piano player-play player-pause player-skip-forward volume equalizer wave-sine waveform movie popcorn ticket theater masks-theater sport-billard ball-football ball-basketball ball-tennis ball-baseball ping-pong run walk swimming skateboard ski-jumping mountain campfire tent beach sunglasses hat wizard cap bow arrow-big-up circle triangle square pentagon hexagons infinity yin-yang peace mood-smile mood-crazy mood-wink mood-cool mood-happy mood-sad mood-surprised mood-nerd mood-kid mood-sing mood-tongue',
'sun moon stars sunrise sunset cloud-rain cloud-storm cloud-snow rainbow tornado wind snowflake temperature umbrella droplet ripple waves mountain volcano trees tree pine leaf plant plant-2 flower seeding cactus mushroom rose christmas-tree butterfly bug fish paw cat dog dog-bowl horse bat deer bird feather egg fox pig rabbit spider whale shark octopus butterfly penguin parrot bone apple cherry lemon carrot pepper avocado salad melon grape banana pear seedling clover acorn garden-cart globe world-latitude comet meteor eclipse moon-stars cloud-moon sun-high haze mist cloud-fog cloud-bolt cloud-sun cloud-wind cloud-drop north-star galaxy atom magnet dna flask microscope telescope brain']:
    groups.append(group.split())
rows=[]; parts=[]
for group,icons in enumerate(groups):
    for name in dict.fromkeys(icons):
        if name in original: body=f'<path d="{original[name]}"/>'
        elif (src/(name+'.svg')).exists():
            body=(src/(name+'.svg')).read_text().split('>',1)[1].split('</svg>')[0]
        else: continue
        i=len(rows)
        rows.append(f'{group} {name}')
        parts.append(f'<g transform="translate(0 {24*i})">{body}</g>')
svg='<svg xmlns="http://www.w3.org/2000/svg" width="48" height="%d" viewBox="0 0 24 %d" fill="none" stroke="white" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">'%(48*len(rows),24*len(rows))+''.join(parts)+'</svg>'
png=subprocess.check_output(['rsvg-convert'],input=svg.encode())
data=subprocess.check_output(['magick','-limit','height','64000','png:-','-alpha','extract','-depth','8','gray:-'],input=png)
assert len(data)==2304*len(rows)
data += (out/'apple-music-note.gray').read_bytes()
rows.append('4 apple-music-note')
(out/'atlas.bin').write_bytes(data)
(out/'names.txt').write_text('\n'.join(rows)+'\n')
print(len(rows))

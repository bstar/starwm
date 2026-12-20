// node tests/playback.cjs /path/to/video.webm [main-thread-work-ms]
// Use a disposable profile, local media and CDP over inherited pipes only.
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { spawn } = require('node:child_process')
const clip = pathToFileURL(fs.realpathSync(process.argv[2])).href
const work = Number(process.argv[3] || 0)
if (!(work >= 0 && work <= 10)) throw Error('expected 0–10 ms of work per animation frame')
const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'starwm-video-'))
const page = path.join(profile, 'video.html')
fs.writeFileSync(page, '<title>STAR/WM pacing test</title><video muted autoplay loop width="350"></video>')
const child = spawn('chromium', ['--user-data-dir=' + profile, '--remote-debugging-pipe',
  '--no-first-run', '--disable-background-networking', '--ozone-platform=wayland',
  '--window-size=430,300', 'about:blank'], {stdio: ['ignore', 'ignore', 'inherit', 'pipe', 'pipe']})
const waiting = new Map()
let id = 0, buffer = '', decoder
function send(method, params = {}, sessionId) {
  return new Promise((resolve, reject) => {
    waiting.set(++id, {resolve, reject})
    child.stdio[3].write(JSON.stringify({id, method, params, sessionId}) + '\0')
  })
}
child.stdio[4].setEncoding('utf8')
child.stdio[4].on('data', chunk => {
  const messages = (buffer + chunk).split('\0')
  buffer = messages.pop()
  for (const raw of messages) {
    const m = JSON.parse(raw)
    if (m.method === 'Media.playerPropertiesChanged') {
      for (const p of m.params.properties) if (p.name === 'kVideoDecoderName') decoder = p.value
    }
    const request = waiting.get(m.id)
    if (!request) continue
    waiting.delete(m.id)
    if (m.error) request.reject(Error(m.error.message))
    else request.resolve(m.result)
  }
})
const timeout = setTimeout(() => { process.exitCode = 1; child.kill() }, 25000)
child.on('exit', code => {
  clearTimeout(timeout)
  if (code) process.exitCode = 1
  fs.rmSync(profile, {recursive: true, force: true, maxRetries: 3})
})
async function run() {
  const target = (await send('Target.getTargets')).targetInfos.find(t => t.type === 'page')
  const {sessionId} = await send('Target.attachToTarget', {targetId: target.targetId, flatten: true})
  await send('Media.enable', {}, sessionId)
  await send('Page.navigate', {url: pathToFileURL(page).href}, sessionId)
  await new Promise(resolve => setTimeout(resolve, 500))
  const response = await send('Runtime.evaluate', {awaitPromise: true, returnByValue: true,
    expression: `(async () => {
      const video = document.querySelector('video')
      video.src = ${JSON.stringify(clip)}
      await video.play()
      const stamps = []
      let measuring = false
      function frame(t) {
        if (measuring) stamps.push(t)
        const end = performance.now() + ${work}
        while (performance.now() < end) {}
        requestAnimationFrame(frame)
      }
      requestAnimationFrame(frame)
      const wait = ms => new Promise(resolve => setTimeout(resolve, ms))
      await wait(2000)
      const start = video.getVideoPlaybackQuality()
      measuring = true
      await wait(6500)
      const stop = video.getVideoPlaybackQuality()
      return {stamps, hidden: document.hidden, total: stop.totalVideoFrames - start.totalVideoFrames,
        dropped: stop.droppedVideoFrames - start.droppedVideoFrames}
    })()`}, sessionId)
  if (response.exceptionDetails) throw Error(JSON.stringify(response.exceptionDetails))
  const {stamps, hidden, total, dropped} = response.result.value
  if (hidden || !total || stamps.length < 2) throw Error('No visible playback sample')
  const intervals = stamps.slice(1).map((t, i) => t - stamps[i]).sort((a,b) => a-b)
  const ms = p => +intervals[Math.floor(p * (intervals.length - 1))].toFixed(2)
  const fps = +(1000 * intervals.length / (stamps.at(-1) - stamps[0])).toFixed(2)
  console.log(JSON.stringify({decoder, work, total, dropped, fps, medianMs: ms(.5), p99Ms: ms(.99), maxMs: ms(1)}))
  await send('Browser.close')
}
run().catch(e => { console.error(e); process.exitCode = 1; child.kill() })

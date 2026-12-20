"""Open-Meteo adapter. Runs in a separate process, never on Wayland dispatch."""
import datetime as dt
import json
import os
from pathlib import Path
import sys
import tempfile
import time
from urllib.parse import urlencode
from urllib.request import urlopen


def get(endpoint, **params):
    with urlopen(endpoint + '?' + urlencode(params), timeout=8) as response:
        return json.loads(response.read(512 * 1024))


def locate(query):
    parts = [s.strip() for s in query.split(',')]
    if len(parts) == 3:
        return parts[0], float(parts[1]), float(parts[2])
    result = get('https://geocoding-api.open-meteo.com/v1/search', name=parts[0], count=50)
    for place in result.get('results', []):
        region = place.get('admin1', '')
        country = place.get('country_code', '')
        if len(parts) == 1 or parts[1].lower() in (region.lower(), country.lower(), place.get('country', '').lower()):
            return place['name'] + ', ' + (region or country), place['latitude'], place['longitude']
    raise ValueError('no matching city')


def fetch(query, unit):
    name, lat, lon = locate(query)
    data = get('https://api.open-meteo.com/v1/forecast', latitude=lat, longitude=lon,
               timezone='auto', forecast_days=7, temperature_unit='fahrenheit' if unit == 'F' else 'celsius',
               wind_speed_unit='mph' if unit == 'F' else 'kmh', precipitation_unit='inch' if unit == 'F' else 'mm',
               current='temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day',
               hourly='temperature_2m,precipitation_probability,weather_code,is_day',
               daily='weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,precipitation_probability_max,precipitation_sum')
    return name, data


def rows(name, data, unit, twelve):
    c, h, d = (data[k] for k in ('current', 'hourly', 'daily'))
    def clock(s):
        if not s:
            return '—'
        return dt.datetime.fromisoformat(s).strftime('%-I:%M %p' if twelve else '%H:%M')
    def pct(n):
        return '—' if n is None else f'{n}%'
    def temp(v):
        return f'{round(v)}°'
    start = h['time'].index(c['time'][:13] + ':00')
    yield [name, temp(c['temperature_2m']) + unit, c['weather_code'], c['is_day'],
           temp(c['apparent_temperature']), pct(c['relative_humidity_2m']),
           str(round(c['wind_speed_10m'])) + (' mph' if unit == 'F' else ' km/h'),
           clock(d['sunrise'][0]), clock(d['sunset'][0]), clock(c['time']),
           str(d['precipitation_sum'][0]) + (' in' if unit == 'F' else ' mm')]
    # Mean synodic cycle from the 2000-01-06 18:14 UTC new moon.
    now = dt.datetime.fromisoformat(c['time'])
    epoch = dt.datetime(2000, 1, 6, 18, 14) + dt.timedelta(seconds=data['utc_offset_seconds'])
    cycle = dt.timedelta(days=29.530588853)
    phase = ((now - epoch) / cycle) % 1
    yield [phase, *((now + cycle * ((q - phase) % 1)).strftime('%b %-d') for q in (0, .25, .5, .75))]
    for i in range(start, start + 8):
        label = dt.datetime.fromisoformat(h['time'][i]).strftime('%-I %p' if twelve else '%H:00')
        yield ['Now' if i == start else label, temp(h['temperature_2m'][i]), pct(h['precipitation_probability'][i]),
               h['weather_code'][i], h['is_day'][i]]
    for i, day in enumerate(d['time']):
        date = dt.date.fromisoformat(day)
        yield ['Today' if i == 0 else date.strftime('%a %d'), d['weather_code'][i],
               pct(d['precipitation_probability_max'][i]), round(d['temperature_2m_min'][i]), round(d['temperature_2m_max'][i])]


def main():
    query, unit, twelve, path, refresh = sys.argv[1:]
    cache = Path(path)
    key = [query, unit]
    previous = None
    try:
        saved = json.loads(cache.read_text())
        if saved['key'] == key and 0 <= time.time() - saved['stamp'] < 21600:
            previous = saved
    except (OSError, ValueError, KeyError, TypeError):
        pass
    status = 'live'
    if previous and time.time() - previous['stamp'] < 900 and refresh != 'refresh':
        name, data = previous['forecast']
    else:
        try:
            name, data = fetch(query, unit)
            list(rows(name, data, unit, twelve == '12'))
        except Exception:
            if not previous:
                raise
            name, data = previous['forecast']
            status = 'cached'
        else:
            try:
                cache.parent.mkdir(parents=True, exist_ok=True)
                with tempfile.NamedTemporaryFile('w', dir=cache.parent, delete=False) as f:
                    json.dump(dict(key=key, stamp=time.time(), forecast=[name, data]), f)
                os.replace(f.name, cache)
            except OSError:
                pass
    print(status)
    for row in rows(name, data, unit, twelve == '12'):
        print(*(str(v).replace('\t', ' ').replace('\n', ' ') for v in row), sep='\t')


if __name__ == '__main__':
    main()

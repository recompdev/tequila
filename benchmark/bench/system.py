"""system.py: the PC a result comes from, as a table for a report. Only looks, and needs no administrator.

What could tell whose PC it is never comes out: no names of the PC or its user, no serial numbers, no paths.

--json     the same for programs"""
import argparse, ctypes, json, re, subprocess, sys
from ctypes import wintypes as w
import tools
UNKNOWN = 'not available'
PLANS = {'381b4222-f694-41f0-9685-ff5bb260df2e': 'Balanced', '8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c': 'High performance', 'a1841308-3541-4fab-bc81-f71556f20b4a': 'Power saver', 'e9a42b02-d5df-448d-aa00-03f14749eb61': 'Ultimate Performance'}
# One start of PowerShell for everything Windows knows. Each line may fail for itself. Only fields that say nothing of the owner are asked for.
ASK = r"""
$ErrorActionPreference = 'SilentlyContinue'; $ProgressPreference = 'SilentlyContinue'; [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false; $o = @{}
$o.cpu = @(Get-CimInstance Win32_Processor | ForEach-Object { @{ name = $_.Name; cores = $_.NumberOfCores; threads = $_.NumberOfLogicalProcessors } })
$o.ram = @(Get-CimInstance Win32_PhysicalMemory | ForEach-Object { @{ bytes = $_.Capacity; speed = $_.ConfiguredClockSpeed; kind = $_.SMBIOSMemoryType } })
$o.cards = @(Get-CimInstance Win32_VideoController | ForEach-Object { @{ name = $_.Name; driver = $_.DriverVersion; date = $(if ($_.DriverDate) { $_.DriverDate.ToString('yyyy-MM-dd') }) } })
$v = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'; $o.windows = @{ name = (Get-CimInstance Win32_OperatingSystem).Caption; version = $v.DisplayVersion; build = "$($v.CurrentBuild).$($v.UBR)" }
$o.hags = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers').HwSchMode
$o.plan = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes').ActivePowerScheme
$b = Get-CimInstance Win32_BaseBoard; $o.board = "$($b.Manufacturer) $($b.Product)"; $f = Get-CimInstance Win32_BIOS; $o.bios = @{ version = $f.SMBIOSBIOSVersion; date = $(if ($f.ReleaseDate) { $f.ReleaseDate.ToString('yyyy-MM-dd') }) }
$n = (Get-Partition -DriveLetter 'LETTER').DiskNumber; $d = Get-PhysicalDisk | Where-Object { $_.DeviceId -eq "$n" } | Select-Object -First 1; $o.disk = @{ media = "$($d.MediaType)"; bus = "$($d.BusType)" }
$o | ConvertTo-Json -Depth 4 -Compress"""


def windows(letter):
    """What Windows says, {} if it says nothing."""
    try: r = subprocess.run(['powershell', '-NoProfile', '-NonInteractive', '-Command', ASK.replace('LETTER', letter)], stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=90)
    except (OSError, subprocess.TimeoutExpired): return {}
    try: return json.loads(r.stdout)
    except ValueError: return {}


def nvidia():
    """[{field: value}] of the cards nvidia-smi knows; what one driver has no word for is missing."""
    smi = tools.nvidia_smi(); names = ('name', 'driver_version', 'vbios_version', 'memory.total', 'power.limit', 'power.default_limit', 'pcie.link.gen.max', 'pcie.link.width.current')
    if not smi: return []
    out = []
    for n in names:
        for i, row in enumerate(tools.asked(smi, [n]) or []):
            if i >= len(out): out.append({})
            if row and not re.match(r'\[', row[0]): out[i][n] = row[0]
    return out


def bar():
    """How much of the card's memory the processor reaches at once, in MiB: all of it with Resizable BAR."""
    try: t = subprocess.run([tools.nvidia_smi(), '-q', '-d', 'MEMORY'], capture_output=True, text=True, errors='replace', timeout=30).stdout if tools.nvidia_smi() else ''
    except (OSError, subprocess.TimeoutExpired): t = ''
    return [float(x) for x in re.findall(r'BAR1 Memory Usage\s+Total\s+: (\d+) MiB', t)]


def screen():
    """(width, height, pictures a second) of the main screen."""
    class Mode(ctypes.Structure):
        _fields_ = [('name', w.WCHAR * 32), ('a', w.WORD * 2), ('size', w.WORD), ('extra', w.WORD), ('b', w.DWORD * 5), ('c', w.SHORT * 5), ('form', w.WCHAR * 32), ('d', w.WORD), ('bits', w.DWORD), ('wide', w.DWORD), ('high', w.DWORD), ('flags', w.DWORD), ('hz', w.DWORD), ('e', w.DWORD * 8)]
    m = Mode(); m.size = ctypes.sizeof(m)
    return (m.wide, m.high, m.hz) if ctypes.windll.user32.EnumDisplaySettingsW(None, -1, ctypes.byref(m)) else None


def rows(of, cards, bars, shows):
    """[(what, value)] from what Windows, nvidia-smi and the screen said."""
    one = lambda v: v if isinstance(v, list) else [v] if v else []
    tidy = lambda s: re.sub(r'\s+', ' ', re.sub(r'\((?:R|TM)\)', '', str(s or ''), flags=re.I)).strip() or UNKNOWN
    out = []; seen = one(of.get('cards')); known = {c.get('name', '').lower() for c in cards}
    for i, c in enumerate(cards):
        mib = tools.number(c.get('memory.total', '')); whose = next((s for s in seen if s.get('name', '').lower() == c.get('name', '').lower()), {}); limit, usual = (tools.number(c.get(k, '')) for k in ('power.limit', 'power.default_limit'))
        out += [('Graphics card', f'{tidy(c.get("name"))}, {f"{mib / 1024:.0f} GB" if mib else UNKNOWN}'), ('Graphics driver', f'{c.get("driver_version", UNKNOWN)}' + (f' ({whose["date"]})' if whose.get('date') else '')),
                ('VBIOS', c.get('vbios_version', UNKNOWN)), ('Power limit', (f'{limit:.0f} W' + (f' (default {usual:.0f} W)' if usual and usual != limit else ', the default' if usual else '')) if limit else UNKNOWN),
                ('PCI Express', f'{c["pcie.link.gen.max"]}.0 x{c["pcie.link.width.current"]}' if 'pcie.link.gen.max' in c and 'pcie.link.width.current' in c else UNKNOWN),
                ('Resizable BAR', ('on' if bars[i] >= mib * .9 else 'off') if i < len(bars) and mib else UNKNOWN)]
    for s in seen:  # cards of other makers, or all of them without nvidia-smi
        if s.get('name', '').lower() not in known: out += [('Graphics card', tidy(s.get('name'))), ('Graphics driver', tools.driver_number(str(s.get('name')), str(s.get('driver') or UNKNOWN)) + (f' ({s["date"]})' if s.get('date') else ''))]
    if not out: out = [('Graphics card', UNKNOWN), ('Graphics driver', UNKNOWN)]
    cpu = one(of.get('cpu')); out.append(('Processor', ', '.join(f'{tidy(c.get("name"))}, {c.get("cores")} cores, {c.get("threads")} threads' for c in cpu) or UNKNOWN))
    ram = one(of.get('ram')); kinds = {24: 'DDR3', 26: 'DDR4', 34: 'DDR5', 35: 'LPDDR5'}; total = sum(int(r.get('bytes') or 0) for r in ram) / 2**30
    out.append(('Memory', f'{total:.0f} GB, {len(ram)} x {total / len(ram):.0f} GB' + (f' {kinds[k]}' if (k := ram[0].get('kind')) in kinds else '') + (f', {ram[0]["speed"]} MT/s' if ram[0].get('speed') else '') if total else UNKNOWN))
    win = of.get('windows') or {}; out.append(('Windows', f'{tidy(win.get("name")).removeprefix("Microsoft ")} {win.get("version") or ""}'.strip() + f', build {win.get("build") or UNKNOWN}' if win.get('name') else UNKNOWN))
    out.append(('Hardware-accelerated GPU scheduling', {2: 'on', 1: 'off'}.get(of.get('hags'), UNKNOWN))); out.append(('Power plan', PLANS.get(str(of.get('plan') or '').lower(), 'another one' if of.get('plan') else UNKNOWN)))
    bios = of.get('bios') or {}; out.append(('Mainboard', tidy(of.get('board')) + (f', BIOS {bios["version"]}' + (f' ({bios["date"]})' if bios.get('date') else '') if bios.get('version') else '')))
    disk = of.get('disk') or {}; out.append(('Disk of the game', ' '.join(x for x in (disk.get('bus'), disk.get('media')) if x and x != 'Unspecified') or UNKNOWN))
    out.append(('Main screen', f'{shows[0]}x{shows[1]}, {shows[2]} Hz' if shows else UNKNOWN))
    return out


def facts():
    sys.stdin = None  # only look, ask nothing
    try: letter = str(tools.game())[:1]
    except SystemExit: letter = ''
    return rows(windows(letter if re.fullmatch('[A-Za-z]', letter) else ''), nvidia(), bar(), screen())


def table(facts):
    return '\n'.join(['| PC | |', '|---|---|', *(f'| {k} | {str(v).replace("|", "/")} |' for k, v in facts)])


if __name__ == '__main__':
    p = argparse.ArgumentParser(allow_abbrev=False, description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); p.add_argument('--json', action='store_true'); a = p.parse_args(); f = facts()
    print(json.dumps([dict(what=k, value=v) for k, v in f], indent=1, ensure_ascii=False) if a.json else table(f))

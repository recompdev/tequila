"""Checks the scripts without the game, in a second: python -m unittest"""
import contextlib, importlib.util, io, json, os, random, re, sys, tempfile, time, unittest
from pathlib import Path
from unittest import mock
import compare, hw, report, run, system, tools


def refused(f, *a):
    try: f(*a)
    except SystemExit as why: return str(why)


class Names(unittest.TestCase):
    def test_what_windows_or_a_path_would_trip_over_is_refused(self):
        for bad in ('', 'a/b', r'a\b', '..', '../x', r'C:\x', 'con', 'NUL.txt', 'a.', ' a', '-x', 'a*', 'x' * 81): self.assertTrue(refused(tools.name, bad), bad)
        for good in ('my run', 'placa-\u00e7\u00e3o', 'v1.1.0', '[x]', 'console'): self.assertEqual(tools.name(good), good)

    def test_variants_have_one_name_each_and_keep_their_paths(self):
        self.assertEqual(tools.variants(['base', r'own: --set "LARP_X=C:\my dlss\new"']), [('base', []), ('own', ['--set', r'LARP_X=C:\my dlss\new'])])
        self.assertIn('at most 60', refused(tools.variants, ['x' * 61])); self.assertIn('Two variants', refused(tools.variants, ['a:', 'A: --ini x=y'])); self.assertIn('quotation', refused(tools.variants, ['a: "x']))


    def test_a_build_by_its_path_as_the_tab_key_writes_it(self):
        for b in ('build-x', r'.\build-x', './build-x/', str(tools.DATA/'build-x') + '\\'): self.assertEqual(tools.folder(b), 'build-x', b)
        for b in ('feat/x', '..', ''): self.assertEqual(tools.folder(b), b)


class Settings(unittest.TestCase):
    def test_what_is_wrong_with_an_option_is_said_before_a_run(self):
        for bad in ('--ini x', '--ini x=', '--ini =x', '--ini a b=c', '--ini x=1\ny=2', '--ini resolution=1920x1080', '--set X', '--set larp_engine=classic', '--set LARP_SKIP_START=0', '--set LARP_LOG=warn', '--set LARP_LOG=larp_gpu=debug'):
            what, kv = bad.split(' ', 1); self.assertTrue(refused(tools.checked, [(what, kv)]), bad)
        self.assertEqual(tools.checked([('--ini', ' FRAME_RATE = 240 '), ('--set', 'larp_x='), ('--set', 'LARP_LOG=larp_gpu=debug,info')]), [('--ini', 'frame_rate=240'), ('--set', 'LARP_X='), ('--set', 'LARP_LOG=larp_gpu=debug,info')])

    def test_every_encoding_and_a_path_with_a_hash(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.object(tools, 'INI', Path(d)/'b.ini'):
            (Path(d)/'c #1').mkdir()
            for enc in ('utf-8', 'utf-8-sig', 'utf-16'):
                tools.INI.write_text(f'# note\ngame = {d}\\c #1\nbuild = b # the new one\ndata = "D:\\x #2"\nsource =\n', encoding=enc)
                self.assertEqual(tools.config(), {'game': rf'{d}\c #1', 'build': 'b', 'data': r'D:\x #2'}, enc)


class Limits(unittest.TestCase):
    def test_what_holds_the_frames_back_is_refused_however_it_is_written(self):
        for bad in ('--ini frame_rate=60', '--ini FRAME_RATE = 144', '--ini frame_rate=default', '--ini frame_generation=2x', '--ini reflex=on', '--ini reflex=boost', '--ini frame_warp=on', '--set LARP_VSYNC=1', '--set larp_vsync=on',
                    '--set LARP_NO_TEARING=1', '--set LARP_TEARING=0', '--set LARP_FRAME_CAP=auto', '--set LARP_PACE=2', '--set LARP_FRAME_RATE=60', '--set LARP_REFLEX=boost', '--set LARP_FRAME_GENERATION=2x', '--set LARP_UNFOCUSED_FPS=30', '--set LARP_PAUSE_IDLE_SECS=60'):
            what, kv = bad.split(' ', 1); self.assertTrue(refused(tools.free, tools.given_to([what, kv])), bad); self.assertTrue(refused(tools.free, tools.given_to([f'{what}={kv}'])), bad)
        self.assertIsNone(refused(tools.free, tools.given_to(['--ini', 'frame_rate=240', '--ini=reflex=off', '--set', 'LARP_VSYNC=0', '--ini', 'upscaler_mode=quality', '--set', 'LARP_CARD_AWAKE=boost'])))
        self.assertIsNone(refused(tools.free, tools.given_to(run.standard())))

    def test_a_limit_outside_tequila_stops_it_and_says_where(self):
        for driver, riva, said in (((60, False), 0, 'Max Frame Rate'), ((0, True), 0, 'Vertical sync'), ((0, False), 114, 'RivaTuner'), ((0, False), 0, None)):
            with mock.patch.object(tools, 'driver_limits', lambda: driver), mock.patch.object(tools, 'rivatuner_limit', lambda: riva):
                why = refused(tools.outside); self.assertIn(said, why) if said else self.assertIsNone(why)

    def test_rivatuner_counts_only_while_it_runs_and_the_game_before_all_programs(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.object(tools, 'FILES86', Path(d)):
            at = Path(d)/'RivaTuner Statistics Server'/'Profiles'; at.mkdir(parents=True); (at/'Global').write_text('[Framerate]\nLimit=114\nLimitDenominator=1\nLimitTime=0\n')
            there = lambda t: mock.patch.object(tools.subprocess, 'run', lambda *a, **k: mock.Mock(stdout=t))
            with there('"explorer.exe","1"'): self.assertEqual(tools.rivatuner_limit(), 0)
            with there('"RTSS.exe","1"'):
                with mock.patch.object(tools, 'limiter_off', lambda: True): self.assertEqual(tools.rivatuner_limit(), 0)
                self.assertEqual(tools.rivatuner_limit(), 114); (at/'tequila.exe.cfg').write_text('Limit=0\n'); self.assertEqual(tools.rivatuner_limit(), 0)

    def test_what_held_the_frames_back_after_all_is_seen_in_the_log(self):
        free = dict(tools.FREE_INI); screen = 'PC renderer: screen: 300 frames shown, 3 with something laid over the picture (2560x1440 of format 28{}); 1 ms\n'; quiet = screen.format(", not held by the screen's refresh")
        self.assertEqual(run.held_back(quiet + 'tick hold since the last line: 2 of 300 ticks held, 1 ms', free, False), [])
        for text, settings, generated in ((screen.format(''), free, False), (quiet + 'tick hold since the last line: 290 of 300 ticks held, 7 ms', free, False), (quiet, free | {'reflex': 'boost'}, False), (quiet, {k: v for k, v in free.items() if k != 'frame_rate'}, False), (quiet, free, True)):
            self.assertEqual(len(run.held_back(text, settings, generated)), 1, text)


    def test_the_limits_of_the_players_own_files_are_named(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(tools.os.environ, {'APPDATA': d}), mock.patch.object(tools, 'given', lambda k: None):
            self.assertEqual(tools.own_limits(), []); home = Path(d)/'app.tequila.launcher'; at = Path(d)/'my data'/tools.TITLE; at.mkdir(parents=True); home.mkdir()
            (at/'settings.ini').write_text('[picture]\nframe_rate = 60\nframe_generation = off\nReflex = on ; low delay\n'); config = home/'launcher-config.json'
            config.write_text(json.dumps(dict(paths=dict(dataDir=str(at.parent)), launch=dict(vsync=True, allowTearing=False, frameCap='off', debugVars='LARP_PACE=2\nLARP_X=1'))), encoding='utf-8-sig')
            self.assertEqual(tools.own_limits(), [('settings.ini', ['frame_rate=60', 'reflex=on']), ('launcher-config.json', ['vsync=true', 'allowTearing=false', 'LARP_PACE=2'])])
            for broken in ('{', '[]', '{"launch": 3, "paths": {"dataDir": 7}}', ''): config.write_text(broken); self.assertEqual(tools.own_limits(), [], broken)


class Generated(unittest.TestCase):
    def test_the_menu_of_the_unlocker_stays_closed(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d); own = d/'MFG-Unlocker'; ini = 'RTX40MFG-UI.ini'; tools.menu_closed(d); self.assertIn('[Overlay]\nFirstLaunchMenuShown=1\n', (d/ini).read_text()); (d/ini).unlink()
            own.mkdir(); (own/ini).write_text('[Overlay]\nFirstLaunchMenuShown=0\nPinnedFps=1\n'); tools.menu_closed(d); self.assertFalse((d/ini).exists()); self.assertNotIn('Pinned', (own/ini).read_text()); self.assertIn('FirstLaunchMenuShown=1', (own/ini).read_text())
            (own/'RTXMFG-tequila-1.log').write_text('x menu(state=2 keys=0 opens=0)\ny menu(state=2 keys=1 opens=1)\n'); (own/'RTXMFG-tequila-1.previous.log').touch(); logs = tools.unlocker_logs(d); self.assertEqual([f.name for f in logs], ['RTXMFG-tequila-1.log']); self.assertEqual(tools.menu_opened(*logs), 1)
            self.assertIsNone(tools.menu_opened(own/'none.log')); (own/'x').write_text('menu(state=2 opens=0)'); self.assertEqual(tools.menu_opened(own/'x'), 0)

    def test_generated_frames_and_their_library_only_come_when_asked_for(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.object(tools, 'tequila', lambda: Path(d)), mock.patch.object(tools, 'cards', lambda: {0: ('NVIDIA GeForce RTX 4070 Ti', 3105, 12282)}):
            self.assertEqual(tools.generation(['--build', 'b']), []); self.assertIn('give --frame-generation', refused(tools.generation, ['--mfg-unlocker']))
            self.assertIn('missing', refused(tools.generation, ['--frame-generation', '3x', '--mfg-unlocker'])); (Path(d)/'mfg').mkdir(); tools.unlocker().touch()
            a = ['--frame-generation=3X', '--mfg-unlocker', '--build', 'b']; self.assertEqual(tools.generation(a)[1], 'frame_generation=3x'); self.assertEqual(a, ['--mfg-unlocker', '--build', 'b'])
            for bad in ('', '5x', 'on', '--build'): self.assertIn('2x, 3x or 4x', refused(tools.generation, ['--frame-generation', bad]))
            with mock.patch.object(tools, 'cards', lambda: {}): self.assertIn('frame_generator=fsr', tools.generation(['--frame-generation', '2x'])); self.assertIn('RTX', refused(tools.generation, ['--frame-generation', '2x', '--mfg-unlocker']))
            with mock.patch.object(tools, 'cards', lambda: {0: ('NVIDIA GeForce RTX 2080', 2100, 8192)}):
                self.assertIn('frame_generator=fsr', tools.generation(['--frame-generation', '2x'])); self.assertIn('frame_generator=dlss', tools.generation(['--frame-generation', '2x', '--mfg-unlocker']))
                self.assertIn('2x at most', refused(tools.generation, ['--frame-generation', '3x', '--mfg-unlocker']))
        for kv in (r'LARP_MFG_UNLOCKER=C:\x\MFGUnlocker.dll', 'LARP_XEMFG=1', 'larp_optiscaler_xefg=1'): self.assertIn('--frame-generation', refused(tools.free, [('--set', kv)]))
        self.assertIsNone(refused(tools.free, [('--set', 'LARP_MFG_UNLOCKER=')]))

    def test_a_run_with_the_library_nobody_asked_for_does_not_count(self):
        free = dict(tools.FREE_INI); made = free | {'frame_generation': '2x', 'reflex': 'on'}; there = r'MFG Unlocker: loaded (C:\x.dll)'
        self.assertEqual((run.held_back('', free, False), run.held_back('', made, True, '2x'), run.held_back(there, made, True, '2x', True)), ([], [], []))
        for a in ((there, free, False), ('', made, False, '2x'), ('', free, False, '2x', True), (there, made, True, '2x'), ('', made | {'frame_rate': '60'}, True, '2x')): self.assertTrue(run.held_back(*a), a)
        self.assertEqual([compare.limiter(c) for c in (dict(free=True), dict(ini=['frame_generation=2x'], mfg_unlocker=True), dict(ini=[]))], ['none', 'frame generation 2x with the MFG Unlocker', 'frame limit or Reflex'])


class Upscaler(unittest.TestCase):
    ASKED = 'settings       x: 3 of 9 options set: resolution=3440x1440, upscaler={}, upscaler_mode={}\n'

    def line(self, name, mode, rest=''): return tools.upscaler(self.ASKED.format(name, mode) + rest)['line']

    def test_every_upscaler_is_one_line(self):
        for want, got in (('DLSS Balanced (K) 1920x1080 > 3840x2160', self.line('dlss', 'balanced', 'x DLSS: made for [1920, 1080] to [3840, 2160], mode 1, model K, number 1\n')),
                          ('DLAA (M) 2560x1440 > 2560x1440', self.line('dlss', 'native', 'x DLSS: made for [2560, 1440] to [2560, 1440], mode 5, model M, number 1\n')),
                          ('FSR Ultra Performance (4.0.2) 854x480 > 2560x1440', self.line('fsr', 'ultra performance', 'x FSR: made for at most [854, 480] to [2560, 1440], marks 0x29: 4.0.2\n')),
                          ('XeSS Quality (2.0.1) 1707x960 > 2560x1440', self.line('xess', 'quality', 'x XeSS: ready (2.0.1, C:/x)\nx XeSS: made for at most [1707, 960] to [2560, 1440], marks 0x1 (ok)\n')), ('off, output 3440x1440', self.line('off', 'quality'))): self.assertEqual(got, want)
        self.assertIn('does not say', self.line('dlss', 'balanced')); self.assertIn('?', tools.upscaler('')['line'])

    def test_what_made_the_pictures_counts_not_what_was_made(self):
        both = 'x DLSS: made for [1707, 960] to [2560, 1440], mode 2, model K, number 1\nx Ray Reconstruction: made for [1707, 960] to [2560, 1440], mode 2, model D, number 2\n'
        self.assertIn('with Ray Reconstruction (D)', self.line('dlss', 'quality', both + 'active_preset=D active_rr=true\n')); self.assertIn('DLSS Quality (K)', self.line('dlss', 'quality', both + 'active_preset=K active_rr=false\n'))

    def test_a_run_that_waited_for_shaders_is_known(self):
        line = '2027-01-01T20:00:00.000000Z  INFO x PC renderer: pipelines: 9 made; {} draws left out until theirs is there (0 deferred by wait budget), 0 for good; waited {} ms; 0 past\n'
        self.assertEqual(tools.waited(line.format(0, 0) + line.format(31, 209)), (209, 31)); self.assertEqual(tools.waited(line.format(0, 0)), (0, 0)); self.assertIsNone(tools.waited('')); self.assertEqual(tools.cold(''), '')

    def test_only_waits_in_the_measured_parts_count(self):
        at = lambda s: f'2027-01-01T20:{s // 60:02}:{s % 60:02}.000000Z  INFO '; sum_ = lambda s, ms: at(s) + f'x PC renderer: pipelines: 9 made; 0 draws left out until theirs is there (0), 0 for good; waited {ms} ms; 0 past\n'
        score = lambda s, name: at(s) + f'x scene: score {name}: 900 frames in 30.0 s, 30.0 fps\n'; log = lambda a, b, c: sum_(10, a) + score(60, 'walk') + sum_(62, a) + sum_(70, a + b) + sum_(100, a + b + c) + score(120, 'drive') + sum_(121, a + b + c)
        self.assertEqual(tools.waited(log(173, 4, 0)), (0, 0)); self.assertEqual(tools.waited(log(173, 4, 81)), (81, 0)); self.assertIn('81 ms', tools.cold(log(0, 0, 81))); self.assertEqual(tools.cold(log(0, 0, 4)), '')


class Profiles(unittest.TestCase):
    def test_a_profile_is_what_the_launcher_says(self):
        with mock.patch.object(tools, 'card', lambda: ('nvidia', True, 16376)):
            console, pro, out = tools.profile('ps5-pro'); rt = tools.profile('ps5-pro-rt')[1]
        self.assertEqual((console, pro['upscaler_mode'], pro['ray_reconstruction'], pro['texture_streaming_quality'], out['frame_rate']), ('series-x', 'quality', 'on', 'high', '60')); self.assertGreater(len(pro), 40)
        self.assertEqual({k for k in rt if rt[k] != pro.get(k)}, {'rt_directional_shadows', 'rt_local_shadows', 'directional_shadow_quality', 'local_shadow_quality', 'steady_indirect_light'})
        self.assertEqual(tools.profile('series-s'), ('series-s', {}, {})); self.assertEqual(tools.profile('series-x')[1]['upscaler_mode'], 'quality')

    def test_no_profile_brings_a_limiter(self):
        for card in (('nvidia', True, 12282), ('nvidia', True, 8188), ('amd', False, 16368), ('intel', False, 16288), ('', False, 0)):
            with mock.patch.object(tools, 'card', lambda: card), mock.patch.object(tools, 'cards', lambda: {}):
                for which in tools.PROFILES: given = run.standard(which); self.assertIsNone(refused(tools.free, tools.given_to(given)), which); self.assertFalse([x for x in given if x.split('=')[0] in tools.LEFT_OUT], which)
                pro = tools.profile('ps5-pro')[1]; self.assertEqual((pro['upscaler'], pro['ray_reconstruction']), {'nvidia': ('dlss', 'on' if card[2] > 10240 else 'off'), 'amd': ('fsr', 'off'), 'intel': ('xess', 'off'), '': ('fsr', 'off')}[card[0]])

    def test_the_name_is_taken_out_of_the_options(self):
        a = ['--profile=PS5-Pro', '--build', 'b']; self.assertEqual((tools.profile_in(a), a), ('ps5-pro', ['--build', 'b'])); self.assertEqual(tools.profile_in([]), 'series-s')
        for bad in (['--profile'], ['--profile', 'ps5'], ['--profile', 'series-s', '--profile', 'series-x'], ['--profile', 'series-s', '--profile=series-x']): self.assertIn('--profile', refused(tools.profile_in, bad))

    def test_the_players_own_profile_is_found(self):
        pro = tools.profile('ps5-pro')[1]; some = dict(list(pro.items())[:20])
        for launch, set_, want in (({}, {}, None), ({'console': 7}, {}, None), ({'console': 'series-s', 'resolution': 'auto'}, pro, 'series-s'), ({'console': 'series-x'}, some, 'series-x'), ({'console': 'series-x', 'resolution': '3440x1440'}, pro, 'ps5-pro')):
            with mock.patch.object(tools, 'own', lambda: (launch, set_)): got = tools.own_profile(); self.assertEqual(got and got[1], want)
        self.assertIn('at 3440x1440', got[0])
        with mock.patch.object(tools, 'own', lambda: ({'console': 'series-x'}, pro)), mock.patch.object(tools, 'ROOT', Path('nowhere/benchmark')): self.assertEqual(tools.own_profile(), ('Series X, dlss quality', 'series-x'))


class Guard(unittest.TestCase):
    def test_cards_get_the_generator_they_have(self):
        for card, much, want in (('NVIDIA GeForce RTX 4070 Ti', '4x', 'dlss'), ('NVIDIA GeForce RTX 5090', '4x', 'dlss'), ('NVIDIA RTX 6000 Ada Generation', '3x', 'dlss'), ('NVIDIA RTX 2000 Ada Generation', '3x', 'dlss'),
                                 ('NVIDIA GeForce RTX 3080', '2x', 'fsr'), ('NVIDIA GeForce RTX 2060 SUPER', '2x', 'fsr'), ('NVIDIA RTX A4000', '2x', 'fsr'), ('Quadro RTX 4000', '2x', 'fsr'), ('NVIDIA GeForce GTX 1060', '2x', 'fsr')):
            with mock.patch.object(tools, 'cards', lambda: {0: (card, 1, 1)}):
                self.assertIn(f'frame_generator={want}', tools.generation(['--frame-generation', much]), card)
                if want == 'fsr': self.assertIn('2x at most', refused(tools.generation, ['--frame-generation', '3x']), card)

    def test_generated_frames_are_asked_for_once(self):
        with mock.patch.object(tools, 'cards', lambda: {0: ('NVIDIA GeForce RTX 4070 Ti', 1, 1)}):
            for more in (['--frame-generation', '3x'], ['--frame-generation=3x'], ['--ini', 'frame_generation=off'], ['--ini=Frame_Generation = off'], ['--set', 'LARP_FRAME_GENERATION=off']): self.assertIn('second time', refused(tools.generation, ['--frame-generation', '2x', *more]), more)

    def test_what_delays_frames_is_refused_and_a_switch_that_is_off_is_not(self):
        for kv in ('LARP_SL_REFLEX_LIMIT=33333', 'LARP_SL_REFLEX_LIMIT=base', 'LARP_SMOOTH_FRAME_PACING=1'): self.assertIn('holds the frames back', refused(tools.free, [('--set', kv)]))
        for kv in ('LARP_MFG_UNLOCKER=off', 'LARP_XEMFG=0', 'LARP_SL_REFLEX_LIMIT=0'): self.assertIsNone(refused(tools.free, [('--set', kv)]), kv)

    def test_a_pc_on_its_battery_does_not_measure(self):
        for plugged, saver, want in ((1, 0, 0), (0, 0, 1), (1, 1, 1), (0, 1, 2), (255, 0, 0)):
            def status(at, plugged=plugged, saver=saver): at._obj.plugged = plugged; at._obj.saver = saver; return 1
            with mock.patch.object(tools.ctypes, 'windll', mock.Mock(kernel32=mock.Mock(GetSystemPowerStatus=status))): self.assertEqual(len(tools.power()), want)

    def test_a_windows_that_saves_power_does_not_measure(self):
        saver, balanced, mode = 'a1841308-3541-4fab-bc81-f71556f20b4a', '381B4222-F694-41F0-9685-FF5BB260DF2E', '961cc777-2547-4f9d-8174-7d86181b8a7a'
        import winreg
        for plan, overlay, slow in ((saver, '', True), (balanced, mode, True), (balanced, '', False), ('7f3c1a52-4b1e-4d6a-9a11-1c2b3d4e5f03', mode, False)):  # (the mode is only that of "Balanced")
            with mock.patch.object(winreg, 'QueryValueEx', lambda key, n: ({'ActivePowerScheme': plan, 'ActiveOverlayAcPowerScheme': overlay}[n], 1)): self.assertEqual(tools.saving(), slow, plan)

    def test_one_benchmark_at_a_time(self):
        other = 'import tools; tools.ALONE = "Local\\\\qa-unit"; print(tools.alone())'
        ask = lambda: tools.subprocess.run([sys.executable, '-B', '-c', other], capture_output=True, text=True, cwd=Path(tools.__file__).parent).stdout.strip()
        with mock.patch.object(tools, 'ALONE', 'Local\\qa-unit'):
            self.assertEqual(ask(), 'True'); self.assertTrue(tools.alone()); self.assertEqual(ask(), 'False')

    def test_the_library_is_known_from_the_log_however_it_came(self):
        for line, there in (('MFG Unlocker: loaded (x)', 1), ("MFG Unlocker: here already, by the player's own hand (version.dll)", 1), ("DLSS INT8: here already, by the player's own hand (x)", 1), ('MFG Unlocker: not loaded: no such file', 0)): self.assertEqual(bool(tools.UNLOCKED.search(line)), bool(there), line)
        self.assertEqual(compare.limiter(dict(free=True), 'MFG Unlocker: loaded (x)'), 'none with the MFG Unlocker')
        self.assertIn('no such file', run.held_back('MFG Unlocker: not loaded: no such file', dict(tools.FREE_INI) | {'frame_generation': '2x'}, True, '2x', True)[0])


class Others(unittest.TestCase):
    def test_programs_that_come_and_go_between_two_looks_count(self):
        before = {0: ('', 0, 0), 4: ('System', 0, 0), 9: ('old.exe', 4, 500)}; now = {0: ('', 0, 600), 4: ('System', 0, 10), 5: ('game.exe', 1, 100), 1: ('python.exe', 4, 0), 7: ('rustc.exe', 4, 50), 9: ('new.exe', 4, 40)}
        use = dict((n, v) for v, n in hw.others(before, now, 1, 1000)); self.assertEqual(use, {'rustc.exe': 5.0, 'new.exe': 4.0, 'short-lived programs': 20.0})
        self.assertNotIn('short-lived programs', dict((n, v) for v, n in hw.others(before, now | {0: ('', 0, 780)}, 1, 1000)))

    def test_only_what_does_not_belong_to_the_benchmark_counts(self):
        then = {0: ('', 0, 0), 4: ('System', 0, 0), 10: ('python.exe', 1, 0), 11: ('tequila.exe', 10, 0), 12: ('tequila.exe', 11, 0), 20: ('browser.exe', 1, 0), 21: ('browser.exe', 20, 0), 30: ('dwm.exe', 1, 0), 40: ('scan.exe', 4, 0)}
        now = {p: (n, parent, 100) for p, (n, parent, _) in then.items()} | {50: ('new.exe', 1, 90)}
        self.assertEqual(hw.others(then, now, 10, 1000), [(20.0, 'browser.exe'), (10.0, 'scan.exe'), (9.0, 'new.exe')])

    def test_windows_answers_and_this_program_is_in_it(self):
        p = hw.processes(); me = p[hw.os.getpid()]; self.assertIn('python', me[0].lower()); self.assertGreater(me[2], 0); self.assertGreater(len(p), 20)

    def test_they_are_counted_while_a_part_is_measured_only(self):
        with tempfile.TemporaryDirectory() as d:
            f = Path(d)/'others.csv'; self.assertEqual(run.other_programs(f, [(20, 10)]), (None, []))
            f.write_text('t,cpu,most,cpu_most\n5,90,load.exe,80\n12,4,a.exe,3\n14,8,b.exe,7\n16,,,\n')
            self.assertEqual(run.other_programs(f, [(20, 10)]), (6, [(3.5, 'b.exe'), (1.5, 'a.exe')]))


class Windows(unittest.TestCase):
    def test_the_black_beside_the_picture_is_not_the_game(self):
        self.assertEqual(tools.game_window([(3440 * 1440, 'tequila-bars', 1), (2560 * 1440, 'game', 2), (300, 'x', 3)]), 2); self.assertIsNone(tools.game_window([]))


class Scenes(unittest.TestCase):
    def test_the_scenes_of_the_benchmark_can_be_told_apart(self):
        for s in run.scenes(): self.assertTrue(run.parts_of(s, tools.written(run.here/'scenes'/s/'scene.txt')), s)

    def test_a_scene_names_files_that_are_there_and_is_written_as_the_game_reads_it(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.object(run, 'here', Path(d)):
            f = Path(d)/'scenes'/'x'/'scene.txt'; f.parent.mkdir(parents=True); steps = 'traffic t.txt\narrive\nwalk w.txt\nwalk off\ntraffic off\nmeasure a 5\n'; f.write_bytes(steps.encode())
            self.assertIn('t.txt, w.txt', refused(run.named, 'x', steps)); [(f.parent/n).write_text('car 1\n0 0 0 0 0 0 0\n' * 3) for n in ('t.txt', 'w.txt')]; self.assertEqual(run.named('x', steps), [('t.txt', 3)])
            for enc in ('utf-8-sig', 'utf-16'): f.write_text(steps, encoding=enc); self.assertIn('UTF-8', refused(run.named, 'x', steps))

    def test_a_scene_given_as_a_path_can_be_marked_as_played(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.object(tools, 'DATA', Path(d)):
            self.assertEqual(run.warm_mark('b', 'short'), Path(d)/'cache-b'/'warm-short')
            marks = [run.warm_mark('b', s) for s in ('C:/my scenes/long', r'D:\my scenes\long', '../long', 'long')]; self.assertEqual(len(set(marks)), 4)
            for m in marks: self.assertEqual(m.parent, Path(d)/'cache-b'); m.parent.mkdir(exist_ok=True); m.touch(); self.assertTrue(m.exists())

    def test_a_scene_without_a_result_is_not_started(self):
        for bad in ('wait 1', 'measure all 10', 'measure a 10\nzone a'): self.assertTrue(refused(run.parts_of, 'x', bad), bad)
        self.assertEqual(run.parts_of('x', 'measure a.1 10\n zone b\n# measure c 1'), ['a.1', 'b'])


class Options(unittest.TestCase):
    def test_a_value_is_never_the_next_option(self):
        a = ['one', '--scene=medium', '--ini', 'a=b']; self.assertEqual((run.option(a, '--scene'), a), ('medium', ['one', '--ini', 'a=b']))
        self.assertIn('needs a value', refused(run.option, ['--scene', '--build', 'x'], '--scene'))


class Compare(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory(); self.addCleanup(d.cleanup); self.data = Path(d.name)
        p = mock.patch.object(tools, 'DATA', self.data); p.start(); self.addCleanup(p.stop)

    def made(self, name, parts, overlay='small', **result):
        d = self.data/'play'/name; d.mkdir(parents=True)
        (d/'outer.log').write_text(''.join(f'scene: score {n}: {round(f * 30)} frames in 30.0 s, {f:.1f} fps, 1% low {f * .8:.1f}, longest 30.0 ms\n' for n, f in parts.items()))
        (d/'config.json').write_text(json.dumps(dict(overlay=overlay, scene='scenes/short/scene.txt'))); (d/'result.json').write_text(json.dumps(dict(valid=True, compare=True) | result))

    def said(self, *a):
        o = io.StringIO()
        with mock.patch.object(sys, 'argv', ['compare.py', *a]), contextlib.redirect_stdout(o):
            if why := refused(compare.main): return why
        return o.getvalue()

    def test_what_cannot_be_compared_is_said(self):
        self.made('a', {'walk': 50, 'drive': 50}); self.made('b', {'walk': 50, 'fog': 90}, 'full'); self.made('c', {'walk': 40}, valid=False, why='it hung')
        t = self.said('a', '--', 'b'); self.assertIn('different display', t); self.assertIn('different parts', t); self.assertNotRegex(t, r'(?m)^overall')
        self.assertIn('it hung', self.said('a', '--', 'c')); self.assertIn('no run', self.said('a', '--', 'x')); self.assertIn('twice', self.said('a', '--', 'a')); self.assertIn('missing', self.said('--', 'a'))

    def test_runs_of_one_side_that_do_not_belong_together_are_named(self):
        facts = dict(scene=None, warnings=[]); said = {}
        for name, a, b in (('same', dict(exe='1', options=['x=1']), dict(exe='1', options=['x=1'])), ('build', dict(exe='1'), dict(exe='2')), ('options', dict(options=['x=1']), dict(options=[])), ('old', dict(exe=None), dict(exe='2'))):
            of = {'a1': facts | a, 'a2': facts | b, 'b1': facts | dict(exe='3', options=['y=1'])}
            with mock.patch.object(compare, 'about', of.get), mock.patch.object(compare, 'read', lambda p: {'walk': (50, 40), 'overall': (50, 40)}), mock.patch.object(sys, 'argv', ['x', 'a1', 'a2', '--', 'b1']), contextlib.redirect_stdout(io.StringIO()) as o: compare.main()
            said[name] = [l for l in o.getvalue().splitlines() if l.startswith('NOTE')]
        self.assertEqual((said['same'], said['old']), ([], [])); self.assertIn('tequila.exe', said['build'][0]); self.assertIn('x=1', said['options'][0])

    def test_chance_is_rarely_called_a_difference_and_a_gain_is_seen(self):
        random.seed(7); real = lambda a, b: abs(compare.mean(a) - compare.mean(b)) > compare.margin(a, b)
        for n in (2, 3, 4):
            of = lambda m: [round(random.gauss(m, .25), 1) for _ in range(n)]  # half a percent, as measured between equal runs
            self.assertLess(sum(real(of(50), of(50)) for _ in range(4000)) / 4000, .065, n)
            self.assertGreater(sum(real(of(50), of(52.5)) for _ in range(1000)) / 1000, .9, n)


class Cards(unittest.TestCase):
    def test_a_column_the_driver_renamed_takes_no_other_with_it(self):
        knows = lambda *gone: lambda smi, fields: None if set(gone) & set(fields) else [[]]
        with mock.patch.object(tools, 'asked', knows()): self.assertIn('clocks_event_reasons.active', tools.columns('x'))
        with mock.patch.object(tools, 'asked', knows('clocks_event_reasons.active')): self.assertEqual(tools.columns('x')[7], 'clocks_throttle_reasons.active')
        with mock.patch.object(tools, 'asked', knows('clocks_event_reasons.active', 'clocks_throttle_reasons.active', 'power.draw')): got = tools.columns('x')
        self.assertEqual((len(got), got[6], got[7], got[9]), (10, 'timestamp', 'timestamp', 'index'))

    def test_the_least_of_three_looks_says_what_others_take_from_the_card(self):
        looks = iter([[['0', '90', '2700'], ['1', '[N/A]', '300']], [['0', '4', '300']], None])
        with mock.patch.object(tools, 'asked', lambda *a: next(looks)), mock.patch.object(tools.time, 'sleep'): self.assertEqual(tools.at_rest('x'), {'0': (4, 300)})

    def test_another_time_zone_is_taken_off_by_the_clock_beside(self):
        hw = [(1000.0 + i, []) for i in range(9)]
        for off in (0, 3 * 3600, -5.5 * 3600, 12.75 * 3600): self.assertAlmostEqual(run.in_step([(t + off + .4, 'v') for t, _ in hw], hw)[0][0], 1000.4, 3, off)
        self.assertEqual(run.in_step([], hw), []); self.assertEqual(run.in_step([(5.0, 'v')], []), [(5.0, 'v')])

    @unittest.skipUnless(importlib.util.find_spec('PIL'), 'needs Pillow')
    def test_the_first_standing_frame_is_found_while_the_picture_still_settles(self):
        import motion  # the steps from picture to picture as the game made them: 30 in motion, then it stands
        for rest in ([6, 5, 4, 4, 4, 3, 3], [2, 2, 2, 2, 2, 2, 2], [7, 6, 5, 4, 4, 4, 4]):
            steps = [68, 66, 63, 75, 67, 68, 67, 73, 65, 74, 70, 77, 74, 84, 85, 85, 84, 89, 98, 84, 100, 80, 89, 71, 64, 74, 73, 75, 74, 64] + rest + [3] * 10
            at = [0]; [at.append(at[-1] + s) for s in steps]
            with mock.patch.object(motion, 'far', lambda a, b: abs(a - b)): self.assertEqual(motion.stopped(at, 'x'), (30, len(at) - 1))

    def test_the_card_the_game_runs_on_counts(self):
        rows = [(t, [6000, 98 if c else 1, 2700 if c else 300, 1300, 60, None, 0, c]) for t in range(5) for c in (0, 1)]
        with mock.patch.object(tools, 'cards', lambda: {0: ('NVIDIA GeForce GT 1030', 1800, 2048), 1: ('NVIDIA GeForce RTX 4070 Ti', 3105, 12282)}): n, got = run.played_on(rows, 'NVIDIA GeForce RTX 4070 Ti')
        self.assertEqual((n, {r[2] for _, r in got}, run.mean([r[5] for _, r in got])), (1, {2700}, None))


class System(unittest.TestCase):
    SAID = dict(cpu=[dict(name='13th Gen Intel(R) Core(TM) i9-13900K', cores=24, threads=32)], ram=[dict(bytes=2**35, speed=4800, kind=34)] * 2, cards=[dict(name='NVIDIA GeForce RTX 4070 Ti', driver='32.0.16.2147', date='2026-11-27')],
                windows=dict(name='Microsoft Windows 11 Pro', version='26H2', build='26300.1'), hags=2, plan='381b4222-f694-41f0-9685-ff5bb260df2e', board='Dell 03C3Y4', bios=dict(version='1.2'), disk=dict(media='SSD', bus='NVMe'))
    CARD = {'name': 'NVIDIA GeForce RTX 4070 Ti', 'driver_version': '621.47', 'vbios_version': '95.04', 'memory.total': '12282', 'power.limit': '200.00', 'power.default_limit': '285.00', 'pcie.link.gen.max': '4', 'pcie.link.width.current': '16'}

    def test_the_pc_is_one_table(self):
        f = dict(system.rows(self.SAID, [self.CARD], [16384.0], (3440, 1440, 144)))
        self.assertEqual((f['Graphics card'], f['Graphics driver'], f['Resizable BAR']), ('NVIDIA GeForce RTX 4070 Ti, 12 GB', '621.47 (2026-11-27)', 'on')); self.assertEqual(f['Power limit'], '200 W (default 285 W)')
        self.assertEqual((f['Processor'], f['Memory'], f['Power plan']), ('13th Gen Intel Core i9-13900K, 24 cores, 32 threads', '64 GB, 2 x 32 GB DDR5, 4800 MT/s', 'Balanced')); self.assertEqual(system.table(list(f.items())).count('\n'), len(f) + 1)

    def test_the_driver_has_the_number_its_maker_gives_it(self):
        for card, windows, said in (('NVIDIA GeForce RTX 4070 Ti', '32.0.16.2147', '621.47'), ('NVIDIA GeForce RTX 2080', '32.0.15.7216', '572.16'), ('NVIDIA X', '31.0.15.99', '500.99'), ('NVIDIA X', '?', '?'), ('NVIDIA X', '621.47', '621.47'), ('AMD Radeon RX 9070 XT', '32.0.21001.9024', '32.0.21001.9024'), ('Intel(R) Arc(TM) B580', '32.0.101.6130', '32.0.101.6130')):
            self.assertEqual(tools.driver_number(card, windows), said)
        self.assertEqual(dict(system.rows(self.SAID, [], [], None))['Graphics driver'], '621.47 (2026-11-27)', 'without nvidia-smi')

    def test_what_nobody_says_is_not_available(self):
        self.assertEqual({v for _, v in system.rows({}, [], [], None)}, {system.UNKNOWN})
        amd = system.rows(dict(cards=dict(name='AMD Radeon RX 9070 XT', driver='32.0.1'), ram=dict(bytes=2**34)), [], [], None); self.assertIn(('Graphics card', 'AMD Radeon RX 9070 XT'), amd); self.assertIn(('Memory', '16 GB, 1 x 16 GB'), amd)
        two = system.rows(dict(self.SAID, cards=[*self.SAID['cards'], dict(name='Intel(R) UHD Graphics 770', driver='31')]), [self.CARD], [256.0], None); self.assertEqual([v for k, v in two if k == 'Graphics card'], ['NVIDIA GeForce RTX 4070 Ti, 12 GB', 'Intel UHD Graphics 770']); self.assertIn(('Resizable BAR', 'off'), two)

    def test_it_never_asks_whose_pc_it_is(self): self.assertNotRegex(system.ASK, r'(?i)serial|username|registereduser|csname|computername|uuid|\bowner|macaddress')


class Report(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory(); self.addCleanup(d.cleanup); self.data = Path(d.name); (self.data/'run').mkdir()
        for what in (mock.patch.object(tools, 'DATA', self.data), mock.patch.object(run, 'RESULTS', self.data/'run'), mock.patch.object(report, 'git', lambda *a: '')): what.start(); self.addCleanup(what.stop)

    def made(self, name, fps, vram=8000, own=True, build='main-1a2b3c4d5', ini=(), sets=(), **result):
        d = self.data/'play'/name; d.mkdir(parents=True); t0 = 1798761600; stamp = lambda s: f'2027-01-01T00:{s // 60:02}:{s % 60:02}.000000Z'  # that is 00:00 UTC
        (d/'outer.log').write_text(f'tequila build version="1.1.0" build="TEQUILA-BUILD-ID:{build};"\nnative         NVIDIA GeForce RTX 4070 Ti, driver 32.0.16.2147, programs\n' + ''.join(f'{stamp(end)}  INFO tequila_pc::scene: scene: score {n}: {round(fps * 30)} frames in 30.0 s, {fps:.1f} fps, 1% low {fps * .8:.1f}, 0.1% low 9.0, median 20.0 ms, 99th percentile 30.0 ms, longest 40.0 ms, over 25 ms: 1\n' for n, end in (('walk', 60), ('drive', 120))))
        (d/'config.json').write_text(json.dumps(dict(overlay='small', scene='scenes/short/scene.txt', exe=build, ini=list(ini), set=list(sets), free=True, start=f'2027-01-01T00:0{len(list((self.data/"play").iterdir()))}:00', cmd=[]))); (d/'result.json').write_text(json.dumps(dict(valid=True, compare=True) | result))
        (d/'hw.csv').write_text('t,cpu,cpu_max_thread,ram_used_mib,commit_mib,game_ws_mib,game_private_mib' + (',game_cpu,game_vram_mib,game_gpu,all_gpu' if own else '') + '\n' + ''.join(f'{t0 + s}.0,30,70,30000,1,15360,20480' + (f',28.5,{vram - 1024 if s >= 30 else 99999},90.0,90.0' if own else '') + '\n' for s in range(121)))
        (d/'gpu.csv').write_text(''.join(f'{run.datetime.fromtimestamp(t0 + s):%Y/%m/%d %H:%M:%S}.000, {vram if s >= 30 else 99999}, 97, 2750, 1300, 70, 200.00, 0x0, 4, 0\n' for s in range(121)))

    def six(self, a=50, b=45, **more):
        for i in (1, 2, 3): self.made(f'main-0101-000000-{i}', a + i / 10); self.made(f'pr-0101-000000-{i}', b + i / 10, build='pr-6e7f8a9b0', **more)
        (self.data/'run'/'series-0101-000000.log').write_text('\n'.join([f'{n}-0101-000000-{i}: done' for i in (1, 2, 3) for n in ('main', 'pr')] + ['main-0101-000000-0: thrown away, unhandled exception 0xc0000005', '', '===== A: main   B: pr', '']))

    def said(self, *a):
        o = io.StringIO()
        with mock.patch.object(sys, 'argv', ['report.py', *a]), contextlib.redirect_stdout(o):
            if (why := refused(report.main)) not in (None, '0', 'False'): return o.getvalue() + why
        return o.getvalue()

    def test_a_series_becomes_a_report(self):
        self.six(vram=9216); t = self.said('0101-000000')
        self.assertIn('**Result on this PC: worse.** pr against main, fps: -10.0 %', t); self.assertIn('| Runs | main, pr, main, pr, main, pr |', t); self.assertIn('thrown away', t.lower()); self.assertIn('0xc0000005', t)
        self.assertRegex(t, r'\| The game: graphics memory, at most \| 6\.81 / 6\.81 / 6\.81 GB \| 8\.00 / 8\.00 / 8\.00 GB \| \+17\.4 % \+/-[\d.]+ \| worse \|'); self.assertRegex(t, r'\| The game: graphics card \|.*no clear difference \|'); self.assertRegex(t, r'\| Whole PC: graphics memory, at most \| 7\.81 /')
        self.assertEqual(report.unfit(t), []); self.assertIn('The game: graphics memory, at most: +17.4 %', self.said('series-0101-000000.log', '--primary', 'vram')); self.assertNotIn('Not known for the game alone', t); self.assertIn('fps in walk', self.said('0101-000000', '--primary', 'fps:walk'))
        names = [f'{n}-0101-000000-{i}' for n in ('main', 'pr') for i in (1, 2, 3)]; self.assertIn('fps: -10.0 %', self.said(*names[:3], '--', *names[3:], '--title', 'x'))

    def test_speed_and_hardware_are_two_answers(self):
        self.six(50, 50, vram=7000); t = self.said('0101-000000'); self.assertIn('**Result on this PC: no clear difference.**', t); self.assertIn('**Speed:** No clear difference: fps, 1 % low.', t)
        self.assertRegex(t, r"\*\*Hardware:\*\* the game's graphics memory -14\.3 % \(6\.81 to 5\.84 GB, better\)\. No clear difference: the game's memory, the game's use of the card, power of the card, the game's use of the processor\."); self.assertIn('**Whole PC** has Windows and every other program', t)
        one = self.said('main-0101-000000-1', '--', 'pr-0101-000000-1'); self.assertIn('Not decided, one run of a side: the game\'s graphics memory -14.3 %', one); self.assertEqual(report.brief('Hardware', report.HARDWARE, lambda k: False, None), '')

    def test_runs_from_before_the_game_alone_was_asked_for(self):
        self.six(50, 50, vram=7000, own=False); t = self.said('0101-000000')
        self.assertIn('graphics memory (whole PC) -12.5 %', t); self.assertIn('The game: memory in the RAM, at most | 15.0', t); self.assertNotIn('The game: graphics', t); self.assertIn('Not known for the game alone, so it stands for everything that ran: graphics memory (whole PC), graphics card (whole PC), processor (whole PC).', t)
        self.assertIn('--primary cardvram has the whole card', self.said('0101-000000', '--primary', 'vram')); self.assertIn('-12.5 %', self.said('0101-000000', '--primary', 'cardvram'))

    def test_what_the_game_alone_uses(self):
        with tempfile.TemporaryDirectory() as d:
            f = Path(d)/'hw.csv'; f.write_text('t,a\n1.0,30,70,30000,1,1024,2048,12.5,,,\n2.0,30,70,30000,1,3072,2048,13.5,,40.0,50.0\n'); self.assertEqual(run.by_game([v for _, v in run.table(f, True)]), (13, 3, 2, None, 40, 80))
            f.write_text('t,a\n1.0,30,70,30000,1,1024,2048\n'); self.assertEqual(run.by_game([v for _, v in run.table(f, True)]), (None, 1, 2, None, None, None))

    def test_windows_is_asked_about_one_program(self):
        card = hw.Card(); self.assertEqual(card.look(0, 1.0), (None, None, None))
        for at in (1.0, 2.0):  # (this test draws nothing: no memory of a card, or hardly any)
            vram, busy, everyone = card.look(os.getpid(), at); self.assertTrue(vram is None or 0 < vram < 2000); self.assertTrue(all(v is None or 0 <= v <= 100 for v in (busy, everyone)))
        with tempfile.TemporaryDirectory() as d:
            stop = hw.start(str(Path(d)/'hw.csv'), os.getpid); time.sleep(2.5); stop.set(); time.sleep(.3); rows = run.table(Path(d)/'hw.csv', True)
            self.assertTrue(rows); self.assertEqual({len(v) for _, v in rows}, {10}); self.assertTrue(all(v[4] > 0 and v[6] is not None and 0 <= v[6] <= 100 for _, v in rows))

    def test_it_says_the_same_as_compare(self):
        for a, b in (([42.7, 41.4, 42.4], [41.3, 41.5, 42.2]), ([38.5, 38.1, 38.7], [34.9, 34.9, 35.0]), ([50, 50], [50, 50.1])):
            self.assertEqual(report.judged('fps', a, b)[2] == 'no clear difference', abs(compare.mean(a) - compare.mean(b)) <= compare.margin(a, b)); self.assertAlmostEqual(report.margin('fps', a, b), compare.margin(a, b))

    def test_runs_that_agree_by_chance_make_no_difference_of_nothing(self):
        self.assertEqual(report.judged('vram', [8.50, 8.50], [8.55, 8.55])[2], 'no clear difference'); self.assertEqual(report.judged('vram', [8.50, 8.50], [9.50, 9.50])[2], 'worse')
        self.assertEqual((report.judged('fps', [50], [60])[2], report.judged('busy', [90, 90], [50, 50])[2], report.judged('fps', [0, 0], [1, 1])), ('', 'less', None))

    def test_what_does_not_belong_together_is_refused(self):
        self.six(); self.made('bad', 50, valid=False, why='it hung'); self.made('unfit', 50, compare=False, warnings=['too hot']); self.made('other', 50, build='x-123456789'); self.made('opt', 50, ini=['a=b'])
        for a, why in ((['bad', '--', 'pr-0101-000000-1'], 'it hung'), (['unfit', '--', 'pr-0101-000000-1'], 'too hot'), (['main-0101-000000-1', 'other', '--', 'pr-0101-000000-1'], 'different builds'), (['main-0101-000000-1', 'opt', '--', 'pr-0101-000000-1'], 'different options'), (['main-0101-000000-1', '--', 'main-0101-000000-1'], 'twice'),
                       (['0101-999999'], 'There is no'), (['0101-000000', '--primary', 'shown'], 'not every run'), (['0101-000000', '--primary', 'busy'], 'one of'), (['0101-000000', '--primary', 'fps:x'], 'the scene has'), (['0101-000000', '--of', 'x'], '--of x'), ([], 'Give one series'), (['a', '--'], 'missing')): self.assertIn(why, self.said(*a), a)

    def test_what_the_sides_differ_in_is_named_without_paths(self):
        for i in (1, 2): self.made(f'off-{i}', 50, sets=['LARP_X=0']); self.made(f'on-{i}', 50, sets=['LARP_X=1', r'LARP_MODS_DIR=C:\Users\me\mods'])
        t = self.said('off-1', 'off-2', '--', 'on-1', 'on-2'); self.assertIn('| LARP_X | 0 | 1 |', t); self.assertIn('| LARP_MODS_DIR | not set | mods |', t); self.assertIn('the same build', t); self.assertNotIn('C:\\', t)
        self.assertIn('not decided', self.said('off-1', '--', 'on-1'))

    def test_what_must_not_be_published_is_found(self):
        with mock.patch.dict(report.os.environ, USERNAME='mirela', COMPUTERNAME='DESKTOP-X1'):
            for bad in (r'in C:\DEV\x', r'`D:\games`', r'\\server\share', '/home/me/x', 'by Mirela.', 'on desktop-x1', 'a@b.org', 'ghp_' + 'a' * 20, '{{NUMBER}}', '--build <BUILD>', 'chrome.exe used 7 %', 'GPU-1a2b3c4d-11-22'): self.assertEqual(len(report.unfit('ok\n' + bad)), 1, bad)
            for good in ('https://github.com/mirela/tequila/pull/1', '@mirela', 'tequila.exe+0x510c644', r'play\pr-1\outer.log', '<details><summary>x', 'ratio 1:2', 'https://x.org/home/a', 'LARP_X=1'): self.assertEqual(report.unfit(good), [], good)


GUIDE = tools.ROOT.parent/'docs'/'benchmark.md'


@unittest.skipUnless(GUIDE.is_file(), 'the folder benchmark alone, without the documents of Tequila')
class Guide(unittest.TestCase):
    """docs/benchmark.md has what the scripts have. Whoever adds an option, a variable or a key adds it there as well."""
    def setUp(self):
        self.text = GUIDE.read_text(encoding='utf-8'); self.code = {p.name: p.read_text(encoding='utf-8') for p in tools.BENCH.glob('*.py') if p != Path(__file__).resolve()}
        self.options = {o for name, t in self.code.items() if name != 'make_ride.py' for o in re.findall(r"(?:add_argument\(|option\(a, |\['?|in \()'(--[a-z][a-z-]+)'", t) + re.findall(r'(?<![\w-])--[a-z][a-z-]+', t.split('"""')[1] if t.startswith('"""') else '')}  # the calls, and what the text at the top of the file says

    def missing(self, names): return sorted(n for n in names if not re.search(rf'(?<![\w-]){re.escape(n)}(?![\w-])', self.text))

    def test_every_option_is_in_it(self):
        self.assertLess({'--scene', '--build', '--warm-up', '--no-warm-up', '--burst', '--reviewed', '--times', '--windy', '--again', '--menu', '--points'}, self.options, 'this test no longer finds the options')
        self.assertEqual(self.missing(self.options), [])

    def test_no_option_is_in_it_that_is_gone(self):
        known = self.options | {'--unshallow', '--depth', '--locked', '--lib'}  # git and cargo
        self.assertEqual(sorted(set(re.findall(r'(?<![\w-])--[a-z][a-z-]+', self.text)) - known), [])

    def test_every_setting_and_variable_the_benchmark_cares_for_is_in_it(self):
        self.assertEqual(self.missing([*tools.FREE_INI, *tools.FREE_SET, *tools.MAKERS, *tools.KEPT, 'LARP_UNFOCUSED_FPS', 'LARP_LOG', *tools.LEFT_OUT]), [])
        for k, v in {**tools.FREE_INI, **tools.FREE_SET}.items(): self.assertRegex(self.text, rf'(?m)^\|[^|]*`{k}`[^|]*\|[^|]*`{v}`', f'{k} is {v} in every run')

    def test_every_profile_key_and_weather_is_in_it(self):
        import scenes
        keys = set(re.findall(r"(?:given|program|ask)\('([a-z-]+)'", self.code['tools.py'])) | {'data', 'build'}; self.assertLess({'game', 'tequila', 'source', 'ffmpeg'}, keys)
        self.assertEqual(self.missing([*tools.PROFILES, *(f'`{k}`' for k in (*keys, *scenes.DEFAULT, *scenes.WEATHER))]), [])

    def test_every_step_of_a_scene_is_in_it(self):
        steps = set(re.findall(r'(?m)^#   ([a-z]+)\b', (tools.ROOT.parent/'native'/'docs'/'scenes'/'test-spot.txt').read_text(encoding='utf-8'))); self.assertGreater(len(steps), 30)
        self.assertEqual(self.missing(f'`{s}`' for s in steps if s != 'set'), [])

    def test_its_links_lead_somewhere(self):
        def anchors(text):  # as GitHub makes them
            return {re.sub(r'[^\w\- ]', '', re.sub(r'`', '', h)).strip().lower().replace(' ', '-') for h in re.findall(r'(?m)^#+ (.+)$', re.sub(r'(?ms)^```.*?^```', '', text))}
        for file in (GUIDE, tools.ROOT/'README.md'):
            text = file.read_text(encoding='utf-8')
            for to in re.findall(r'\]\(([^)\s]+)\)', text):
                if to.startswith('http'): continue
                path, _, at = to.partition('#'); there = (file.parent/path).resolve() if path else file
                self.assertTrue(there.exists(), f'{file.name}: {to}')
                if at: self.assertIn(at, anchors(there.read_text(encoding='utf-8')), f'{file.name}: {to}')




if __name__ == '__main__': unittest.main()

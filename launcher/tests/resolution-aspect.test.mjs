import assert from 'node:assert/strict'
import { test } from 'node:test'
import { autoResolution, resolutionAspect, resolutionForAspect } from '../src/controls.ts'

test('3840x1200 is 32:10, apart from 32:9 and 21:9', () => {
  assert.equal(resolutionAspect('3840x1200'), '32:10')
  assert.equal(resolutionAspect('3840x1080'), '32:9')
  assert.equal(resolutionAspect('5120x1440'), '32:9')
  assert.equal(resolutionAspect('3840x1600'), '21:9')
})

test('choosing 32:10 picks 3840x1200', () => {
  const sizes = ['5120x1440', '3840x1600', '3840x1200', '3840x1080', '2560x1440']
  const display = { displayWidth: 3840, displayHeight: 1200 }
  assert.equal(resolutionForAspect('32:10', '2560x1440', sizes, display), '3840x1200')
  assert.equal(resolutionForAspect('32:10', '3840x1200', sizes, display), '3840x1200')
})

// The same as `auto_draws_no_more_than_the_screen_shows` in src-tauri/src/hardware.rs.
test('Auto names the size the game starts at', () => {
  const auto = (console, displayWidth, displayHeight, ultrawide = false) =>
    autoResolution({ console, ultrawide }, { displayWidth, displayHeight })
  assert.equal(auto('series-x', 2560, 1440), '2560x1440')
  assert.equal(auto('series-x', 1920, 1080), '1920x1080')
  assert.equal(auto('series-x', 2560, 1600), '2560x1440')
  assert.equal(auto('series-x', 3440, 1440), '2560x1440')
  assert.equal(auto('series-x', 1600, 900), '1280x720')
  assert.equal(auto('series-x', 1024, 768), '1280x720')
  assert.equal(auto('series-x', 3840, 2160), '3840x2160')
  assert.equal(auto('series-x', 5120, 2880), '3840x2160')
  assert.equal(auto('series-s', 2560, 1440), '1920x1080')
  assert.equal(auto('series-x', 3440, 1440, true), '3440x1440')
  assert.equal(auto('series-s', 3440, 1440, true), '3440x1440')
})

test('Auto names no size while the screen is unknown', () => {
  assert.equal(autoResolution({ console: 'series-x', ultrawide: false }, undefined), undefined)
  assert.equal(autoResolution({ console: 'series-x', ultrawide: false }, { displayWidth: null, displayHeight: null }), undefined)
})

test('Auto goes by the screen Native is told to start on', () => {
  const hardware = {
    displayWidth: 1920,
    displayHeight: 1080,
    monitors: [{ index: 1, width: 1920, height: 1080 }, { index: 2, width: 2560, height: 1440 }],
  }
  const auto = (engine, display) => autoResolution({ console: 'series-x', ultrawide: false, engine, display }, hardware)
  assert.equal(auto('native', '2'), '2560x1440')
  assert.equal(auto('native', 'default'), '1920x1080')
  assert.equal(auto('native', '3'), '1920x1080')
  assert.equal(auto('classic', '2'), '1920x1080')
})

// The same as `a_resolution_chosen_in_the_game_counts_before_auto` in src-tauri/src/hardware.rs.
test('Auto names the Resolution chosen in the game', () => {
  const auto = (inFile, ultrawide = false, displayWidth = 2560) =>
    autoResolution({ console: 'series-x', ultrawide }, { displayWidth, displayHeight: 1440 }, inFile)
  assert.equal(auto(null), '2560x1440')
  assert.equal(auto('3840x2160'), '3840x2160')
  assert.equal(auto('1280x720'), '1280x720')
  assert.equal(auto('3200x1350'), '3200x1350')
  assert.equal(auto('1920x1080', true, 3440), '3440x1440')
  assert.equal(auto('3200x1350', true, 3440), '3200x1350')
  assert.equal(autoResolution({ console: 'series-x', ultrawide: false }, undefined, '1920x1080'), '1920x1080')
})

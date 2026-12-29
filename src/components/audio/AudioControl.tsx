import { useEffect, useRef, useState } from 'react';
import { Music, Volume2, VolumeX } from 'lucide-react';
import type { AudioCue, AudioSettings, SceneDescriptor } from '../../types/ipc';
import { formatSnakeLabel } from '../../lib/srd';
import { audioEngine } from '../../lib/audioEngine';

interface AudioControlProps {
  audioSettings: AudioSettings;
  currentScene?: SceneDescriptor | null;
  onChangeAudio: (next: AudioSettings) => void;
}

const TEST_CUES: Array<{ cue: AudioCue; label: string }> = [
  { cue: 'dice_clatter', label: 'Dice' },
  { cue: 'sword_clash', label: 'Sword' },
  { cue: 'spell_cast', label: 'Spell' },
  { cue: 'door_creak', label: 'Door' },
  { cue: 'tavern_cheer', label: 'Tavern' },
  { cue: 'level_up', label: 'Level Up' },
  { cue: 'danger_sting', label: 'Danger' },
];

export function AudioControl({
  audioSettings,
  currentScene,
  onChangeAudio,
}: AudioControlProps) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    function handleOutsideClick(e: MouseEvent) {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    }
    if (open) {
      document.addEventListener('mousedown', handleOutsideClick);
      return () => document.removeEventListener('mousedown', handleOutsideClick);
    }
  }, [open]);

  function update(patch: Partial<AudioSettings>) {
    const next = { ...audioSettings, ...patch };
    audioEngine.updateSettings(next);
    onChangeAudio(next);
  }

  return (
    <div ref={wrapRef} className="relative">
      <div className="flex items-center">
        <button
          type="button"
          onClick={() => update({ muted: !audioSettings.muted })}
          title={audioSettings.muted ? 'Unmute Audio' : 'Mute Audio'}
          className={`inline-flex items-center gap-1 rounded-l-lg border border-r-0 border-obsidian-700 px-2 py-1.5 text-xs transition ${
            audioSettings.muted
              ? 'bg-obsidian-950 text-parchment-400 hover:text-parchment-200'
              : 'bg-obsidian-850 text-amber-300 hover:bg-obsidian-800'
          }`}
        >
          {audioSettings.muted ? (
            <VolumeX className="h-4 w-4" />
          ) : (
            <Volume2 className="h-4 w-4" />
          )}
        </button>
        <button
          type="button"
          onClick={() => setOpen((v) => !v)}
          title="Audio Mixer & Biome Ambience"
          className="inline-flex items-center gap-1 rounded-r-lg border border-obsidian-700 bg-obsidian-850 px-2 py-1.5 text-xs text-parchment-200 transition hover:border-amber-500/40 hover:text-amber-200"
        >
          <Music className="h-3.5 w-3.5" />
          <span className="hidden xl:inline">Audio</span>
        </button>
      </div>

      {open && (
        <div className="absolute right-0 top-10 z-50 w-72 rounded-xl border border-obsidian-700 bg-obsidian-900 p-3.5 shadow-2xl space-y-3 text-xs">
          <div className="flex items-center justify-between">
            <span className="font-semibold text-parchment-100">Web Audio Mixer</span>
            <button
              type="button"
              onClick={() => update({ muted: !audioSettings.muted })}
              className={`rounded-md border px-2 py-0.5 text-[11px] font-medium ${
                audioSettings.muted
                  ? 'border-red-500/40 bg-red-500/15 text-red-200'
                  : 'border-emerald-500/40 bg-emerald-500/15 text-emerald-200'
              }`}
            >
              {audioSettings.muted ? 'Muted' : 'Active'}
            </button>
          </div>

          {currentScene && (
            <div className="rounded-lg border border-obsidian-800 bg-obsidian-950/75 px-2.5 py-1.5 text-[11px] text-parchment-300">
              Ambience:{' '}
              <span className="font-medium text-amber-300">
                {formatSnakeLabel(currentScene.biome)}
              </span>{' '}
              · {formatSnakeLabel(currentScene.weather)} · {formatSnakeLabel(currentScene.mood)}
            </div>
          )}

          <div className="space-y-2">
            <label className="block space-y-1">
              <div className="flex justify-between text-[11px] text-parchment-300">
                <span>Master Volume</span>
                <span className="font-mono">{Math.round(audioSettings.master_volume * 100)}%</span>
              </div>
              <input
                type="range"
                min={0}
                max={1}
                step={0.05}
                value={audioSettings.master_volume}
                onChange={(e) =>
                  update({ master_volume: Number(e.target.value), muted: false })
                }
                className="w-full accent-amber-500"
              />
            </label>

            <label className="block space-y-1">
              <div className="flex justify-between text-[11px] text-parchment-300">
                <span>Biome Ambience</span>
                <span className="font-mono">
                  {Math.round(audioSettings.ambience_volume * 100)}%
                </span>
              </div>
              <input
                type="range"
                min={0}
                max={1}
                step={0.05}
                value={audioSettings.ambience_volume}
                onChange={(e) =>
                  update({ ambience_volume: Number(e.target.value), muted: false })
                }
                className="w-full accent-amber-500"
              />
            </label>

            <label className="block space-y-1">
              <div className="flex justify-between text-[11px] text-parchment-300">
                <span>SFX &amp; Dice Foley</span>
                <span className="font-mono">{Math.round(audioSettings.sfx_volume * 100)}%</span>
              </div>
              <input
                type="range"
                min={0}
                max={1}
                step={0.05}
                value={audioSettings.sfx_volume}
                onChange={(e) => update({ sfx_volume: Number(e.target.value), muted: false })}
                className="w-full accent-amber-500"
              />
            </label>
          </div>

          <div className="border-t border-obsidian-800 pt-2.5 space-y-1.5">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-parchment-400">
              Audition SFX Cues
            </div>
            <div className="flex flex-wrap gap-1">
              {TEST_CUES.map(({ cue, label }) => (
                <button
                  key={cue}
                  type="button"
                  onClick={() => {
                    if (audioSettings.muted) update({ muted: false });
                    audioEngine.playCue(cue);
                  }}
                  className="rounded-md border border-obsidian-700 bg-obsidian-950 px-2 py-1 text-[11px] text-parchment-200 hover:border-amber-500/50 hover:text-amber-200"
                >
                  {label}
                </button>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

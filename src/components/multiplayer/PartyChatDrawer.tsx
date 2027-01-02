import { useEffect, useRef, useState } from 'react';
import { MessageSquare, Send, Sparkles, Users, X } from 'lucide-react';
import type { PartyChatMessage, PeerPresence } from '../../types/ipc';

interface PartyChatDrawerProps {
  messages: PartyChatMessage[];
  roster: PeerPresence[];
  localPeerId: string;
  onSendMessage: (text: string, inCharacter: boolean) => Promise<void>;
  onClose: () => void;
}

function formatTime(epochSec: number): string {
  try {
    return new Date(epochSec * 1000).toLocaleTimeString([], {
      hour: '2-digit',
      minute: '2-digit',
    });
  } catch {
    return '';
  }
}

export function PartyChatDrawer({
  messages,
  roster,
  localPeerId,
  onSendMessage,
  onClose,
}: PartyChatDrawerProps) {
  const [text, setText] = useState('');
  const [inCharacter, setInCharacter] = useState(false);
  const [sending, setSending] = useState(false);
  const endRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [messages.length]);

  async function handleSubmit(e?: React.FormEvent) {
    e?.preventDefault();
    const trimmed = text.trim();
    if (!trimmed || sending) return;
    setSending(true);
    try {
      setText('');
      await onSendMessage(trimmed, inCharacter);
    } finally {
      setSending(false);
    }
  }

  const onlineCount = roster.filter((r) => r.connected).length;

  return (
    <div className="fixed inset-0 z-40 flex justify-end bg-black/55 backdrop-blur-[1px]">
      <div className="flex h-[100dvh] w-full max-w-sm flex-col border-l border-obsidian-700 bg-obsidian-900 shadow-2xl">
        {/* Header */}
        <div className="safe-top-lg safe-right flex items-center justify-between border-b border-obsidian-700 px-4 py-3">
          <div className="flex items-center gap-2 min-w-0">
            <MessageSquare className="h-4 w-4 text-amber-400 shrink-0" />
            <div className="min-w-0">
              <h3 className="truncate font-serif text-sm font-bold text-parchment-50">
                Party Chat
              </h3>
              <div className="flex items-center gap-1 text-[10px] text-parchment-400">
                <Users className="h-3 w-3 text-emerald-400" />
                {onlineCount} connected · P2P QUIC (never sent to LLM)
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close party chat"
            className="touch-target flex items-center justify-center rounded-lg p-1.5 text-parchment-400 hover:bg-obsidian-800 hover:text-parchment-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Message List */}
        <div className="flex-1 overflow-y-auto p-3 space-y-2.5 text-xs">
          {messages.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center px-6 text-center text-parchment-400 space-y-2">
              <MessageSquare className="h-7 w-7 text-obsidian-600" />
              <p>
                Coordinate tactics out-of-character or banter in-character. Party chat travels
                directly over your encrypted QUIC table connection.
              </p>
            </div>
          ) : (
            messages.map((msg) => {
              const isMine = msg.sender_peer_id === localPeerId;
              return (
                <div
                  key={msg.message_id}
                  className={`flex flex-col ${isMine ? 'items-end' : 'items-start'}`}
                >
                  <div
                    className={`max-w-[90%] rounded-xl border px-3 py-2 space-y-1 ${
                      msg.in_character
                        ? 'border-amber-500/40 bg-amber-500/10 text-parchment-100'
                        : isMine
                          ? 'border-sky-500/35 bg-sky-500/10 text-parchment-100'
                          : 'border-obsidian-700 bg-obsidian-950/90 text-parchment-200'
                    }`}
                  >
                    <div className="flex items-center justify-between gap-2 text-[10px]">
                      <span className="font-semibold text-amber-300">
                        {msg.in_character && msg.character_name
                          ? msg.character_name
                          : msg.sender_name}
                        {msg.in_character && msg.character_name && (
                          <span className="ml-1 font-normal text-parchment-400">
                            ({msg.sender_name})
                          </span>
                        )}
                      </span>
                      <div className="flex items-center gap-1 shrink-0">
                        <span
                          className={`rounded px-1 py-0.2 font-mono text-[9px] uppercase ${
                            msg.in_character
                              ? 'bg-amber-500/25 text-amber-200'
                              : 'bg-obsidian-800 text-parchment-400'
                          }`}
                        >
                          {msg.in_character ? 'IC' : 'OOC'}
                        </span>
                        <span className="text-parchment-400/80">
                          {formatTime(msg.timestamp_epoch_s)}
                        </span>
                      </div>
                    </div>
                    <p
                      className={`whitespace-pre-wrap break-words leading-relaxed ${
                        msg.in_character ? 'font-serif italic text-[13px]' : 'text-xs'
                      }`}
                    >
                      {msg.in_character ? `“${msg.text}”` : msg.text}
                    </p>
                  </div>
                </div>
              );
            })
          )}
          <div ref={endRef} />
        </div>

        {/* Composer */}
        <form
          onSubmit={handleSubmit}
          className="safe-bottom safe-right border-t border-obsidian-800 bg-obsidian-950/90 p-3 space-y-2"
        >
          <div className="flex items-center justify-between text-[11px]">
            <div className="inline-flex items-center gap-1 rounded-lg border border-obsidian-700 bg-obsidian-900 p-0.5">
              <button
                type="button"
                onClick={() => setInCharacter(false)}
                className={`rounded-md px-2 py-0.5 font-semibold transition ${
                  !inCharacter
                    ? 'bg-obsidian-700 text-parchment-100'
                    : 'text-parchment-400 hover:text-parchment-200'
                }`}
              >
                OOC Table Talk
              </button>
              <button
                type="button"
                onClick={() => setInCharacter(true)}
                className={`inline-flex items-center gap-1 rounded-md px-2 py-0.5 font-semibold transition ${
                  inCharacter
                    ? 'bg-amber-500/25 text-amber-200'
                    : 'text-parchment-400 hover:text-parchment-200'
                }`}
              >
                <Sparkles className="h-3 w-3" />
                In-Character
              </button>
            </div>
          </div>

          <div className="flex items-end gap-2">
            <input
              type="text"
              value={text}
              onChange={(e) => setText(e.target.value)}
              maxLength={2000}
              placeholder={
                inCharacter
                  ? 'Speak as your character...'
                  : 'Message your party (OOC)...'
              }
              className="min-w-0 flex-1 rounded-xl border border-obsidian-700 bg-obsidian-900 px-3 py-2 text-xs text-parchment-100 placeholder:text-parchment-400 focus:border-amber-500 focus:outline-none"
            />
            <button
              type="submit"
              disabled={sending || !text.trim()}
              className="touch-target inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-amber-500 text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
              aria-label="Send party chat message"
            >
              <Send className="h-4 w-4" />
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}

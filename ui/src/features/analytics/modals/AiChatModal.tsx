/* @tachyon-full-only:start */
import { useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { IconWarning } from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { asRecord, asString, extractErrorMessage } from '../helpers';

interface ChatMessage {
  sender: 'user' | 'assistant';
  text: string;
  timestamp: string;
  llmError?: string;
}

const MAX_CHAT_MESSAGES = 100;

function nowTime(): string {
  return new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
}

function initialGreeting(): ChatMessage {
  return {
    sender: 'assistant',
    text: tr(
      'Здравствуйте! Я AI-ассистент Tachyon. Задайте вопрос о маршрутизации, диагностике или настройках роутера.',
      'Hello! I am Tachyon AI Assistant. Ask me about routing, diagnostics, or router settings.',
    ),
    timestamp: nowTime(),
  };
}

let sharedChatHistory: ChatMessage[] = [initialGreeting()];

function pushHistory(msg: ChatMessage): ChatMessage[] {
  const next = [...sharedChatHistory, msg];
  if (next.length > MAX_CHAT_MESSAGES) {
    next.splice(1, next.length - MAX_CHAT_MESSAGES);
  }
  sharedChatHistory = next;
  return next;
}

function extractAnswer(raw: unknown): { text: string; llmError: string } {
  const rec = asRecord(raw);
  const text = asString(
    rec.report,
    asString(
      rec.summary,
      asString(rec.analysis, asString(rec.message, asString(rec.raw, tr('Не получен ответ от AI-сервиса.', 'No response from AI service.')))),
    ),
  );
  return {
    text,
    llmError: asString(rec.llm_error).trim(),
  };
}

export function AiChatModalContent({ modalId }: { modalId: string }) {
  const [messages, setMessages] = useState<ChatMessage[]>(() => sharedChatHistory);
  const [input, setInput] = useState('');
  const [busy, setBusy] = useState(false);
  const [fallbackWarning, setFallbackWarning] = useState('');
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (listRef.current) {
      listRef.current.scrollTop = listRef.current.scrollHeight;
    }
  }, [messages]);

  const sendMessage = async (overrideText?: string) => {
    const text = (overrideText ?? input).trim();
    if (!text || busy) return;
    setBusy(true);
    setFallbackWarning('');
    if (!overrideText) setInput('');

    pushHistory({ sender: 'user', text, timestamp: nowTime() });
    const thinking: ChatMessage = {
      sender: 'assistant',
      text: tr('Думает...', 'Thinking...'),
      timestamp: nowTime(),
    };
    setMessages([...sharedChatHistory, thinking]);

    try {
      const res = await endpoints.diagnostics.aiDoctor({ query: text });
      const { text: answer, llmError } = extractAnswer(res);
      if (llmError) setFallbackWarning(llmError);
      setMessages(
        pushHistory({
          sender: 'assistant',
          text: answer,
          timestamp: nowTime(),
          llmError: llmError || undefined,
        }),
      );
    } catch (err) {
      const errMsg = extractErrorMessage(err, tr('Сервер недоступен', 'Server unavailable'));
      setMessages(
        pushHistory({
          sender: 'assistant',
          text: `${tr('Ошибка AI-сервиса', 'AI service error')}: ${errMsg}`,
          timestamp: nowTime(),
        }),
      );
    } finally {
      setBusy(false);
    }
  };

  const quickPrompts = [
    { label: tr('Проверить YouTube', 'Check YouTube'), query: 'Check YouTube availability' },
    { label: tr('Почему не работает Discord?', 'Why Discord fails?'), query: 'Why Discord fails?' },
    { label: tr('Полная диагностика', 'Full System Diagnostic'), query: 'Run full system diagnostic' },
  ];

  return (
    <div class="ty-stack" style={{ gap: '10px' }}>
      <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap' }}>
        {quickPrompts.map((qp) => (
          <button
            key={qp.query}
            type="button"
            class="ty-fuzzer-chip"
            disabled={busy}
            onClick={() => void sendMessage(qp.query)}
          >
            {qp.label}
          </button>
        ))}
      </div>

      {fallbackWarning && (
        <div
          class="ty-verdict-card is-warn"
          style={{ flexDirection: 'row', alignItems: 'center', gap: '8px', padding: '8px 10px', fontSize: '12px' }}
        >
          <IconWarning size={14} />
          <span>LLM fallback: {fallbackWarning}</span>
        </div>
      )}

      <div ref={listRef} class="ty-chat-list">
        {messages.map((msg, idx) => (
          <div
            key={`${msg.timestamp}-${idx}`}
            class={`ty-chat-bubble ${msg.sender === 'user' ? 'ty-chat-bubble--user' : 'ty-chat-bubble--assistant'}`}
          >
            <div>{msg.text}</div>
            <span class="ty-chat-time">{msg.timestamp}</span>
          </div>
        ))}
      </div>

      <div style={{ display: 'flex', gap: '8px', alignItems: 'center' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 auto', minWidth: 0 }}
          disabled={busy}
          value={input}
          placeholder={tr('Задайте вопрос AI-ассистенту Tachyon...', 'Ask Tachyon AI Assistant a question...')}
          onInput={(e) => setInput((e.currentTarget as HTMLInputElement).value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              void sendMessage();
            }
          }}
        />
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={busy || !input.trim()}
          onClick={() => void sendMessage()}
        >
          {busy ? tr('Думает...', 'Thinking...') : tr('Отправить', 'Send')}
        </button>
      </div>

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openAiChatModal(): void {
  const modalId = 'diag-ai-chat';
  openModal({
    id: modalId,
    title: tr('AI Чат и ассистент Tachyon', 'AI Chat & Tachyon Assistant'),
    size: 'lg',
    content: <AiChatModalContent modalId={modalId} />,
  });
}
/* @tachyon-full-only:end */

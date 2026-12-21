import { useAppStore } from '../state/appStore';
import { Button } from './Button';

/**
 * "AI anahtarı bağla" link (E-04 status bar, E-17 invite). BYOK settings are a
 * later ticket (#07); until then the action explains that it is not wired yet.
 */
export function AiKeyLink({ className }: { className?: string }) {
  const setAnnouncement = useAppStore((s) => s.setAnnouncement);
  return (
    <Button
      variant="link"
      className={className}
      onClick={() => setAnnouncement('AI anahtarı bağlama bu sürümde henüz hazır değil (yakında).')}
    >
      AI anahtarı bağla
    </Button>
  );
}

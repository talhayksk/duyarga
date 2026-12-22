import { useNavigate } from 'react-router-dom';
import { Button } from './Button';

/**
 * "AI anahtarı bağla" invite/link (E-04 status bar, E-17 invite, B-08):
 * opens the BYOK settings page E-07.
 */
export function AiKeyLink({ className }: { className?: string }) {
  const navigate = useNavigate();
  return (
    <Button variant="link" className={className} onClick={() => navigate('/settings/ai')}>
      AI anahtarı bağla
    </Button>
  );
}

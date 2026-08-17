import { UserCard } from './UserCard';
import { useAuth } from './useAuth';

export function RegisterForm() {
  useAuth();
  fetch('/api/users', { method: 'POST' });
  return <UserCard />;
}

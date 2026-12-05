CREATE TABLE public.users (
  id INT PRIMARY KEY,
  email_address TEXT NOT NULL,
  name TEXT NOT NULL,
  status_col TEXT,
  role TEXT,
  created_at TIMESTAMP
);

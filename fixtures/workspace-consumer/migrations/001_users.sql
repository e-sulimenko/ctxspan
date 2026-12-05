CREATE SCHEMA app;

CREATE TABLE app.users (
  user_id UUID PRIMARY KEY,
  email TEXT NOT NULL
);

CREATE TABLE public.users (
  user_id UUID PRIMARY KEY,
  email TEXT NOT NULL
);

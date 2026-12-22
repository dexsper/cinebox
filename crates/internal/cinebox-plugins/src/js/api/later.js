function refuse(name) {
  return () => {
    throw new Error(`${name} is not supported by this version of Cinebox yet`);
  };
}

/**
 * Names of the next versions. A plugin that imports them loads, and fails only where it uses them.
 */
export const {
  signal,
  computed,
  effect,
  resource,
  navigate,
  play,
  toast,
  Page,
  Hero,
  Stack,
  Text,
  Image,
  Button,
  Tabs,
  List,
  Row,
  Grid,
  Shelf,
  Card,
  Facts,
  Toggle,
  TextField,
  Select,
  Spinner,
  Empty,
  ErrorView,
} = new Proxy({}, { get: (_target, name) => refuse(name) });

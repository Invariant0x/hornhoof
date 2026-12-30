#!/bin/sh
# Claude of the walk: the released program, except that its sign-in is played. The invented sign-in and what the
# program needs to talk to the stand-in are written where `claude auth login` writes its own.
if [ "$1 $2" = "auth login" ]; then
  umask 077
  echo '{"env":{"ANTHROPIC_BASE_URL":"http://127.0.0.1:9911","CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC":"1","DISABLE_AUTOUPDATER":"1"}}' > "$CLAUDE_CONFIG_DIR/settings.json"
  echo '{"claudeAiOauth":{"accessToken":"invented","refreshToken":"invented","expiresAt":4102444800000,"scopes":["user:inference","user:profile"],"subscriptionType":"max"}}' > "$CLAUDE_CONFIG_DIR/.credentials.json"
  echo "https://claude.ai/oauth/authorize?walkwalkwalkwalkwalkwalkwalkwalkwalkwalkwalk"
  exit 0
fi
exec /opt/walk/claude "$@"

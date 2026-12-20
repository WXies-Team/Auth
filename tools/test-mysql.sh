#!/usr/bin/env bash
# Run as an unprivileged user. The only argument is the MySQL 8 installation prefix.
set -euo pipefail
umask 077
[[ $EUID != 0 && $# == 1 ]] || { echo 'Usage (non-root): bash tools/test-mysql.sh /path/to/usr' >&2; exit 2; }
base=$(realpath "$1")
server=$base/sbin/mysqld
client=$base/bin/mysql
[[ -x $server && -x $client ]]
dir=$(mktemp -d /tmp/opencode/auth-mysql.XXXXXXXX)
cd "$dir"
export HOME="$dir" MYSQL_TEST_LOGIN_FILE="$dir/no-login" MYSQL_HISTFILE=/dev/null
unset MYSQL_PWD MYSQL_HOST MYSQL_TCP_PORT MYSQL_UNIX_PORT
export LD_LIBRARY_PATH="$base/lib/$(uname -m)-linux-gnu:$base/lib"
"$server" --no-defaults --version | grep -q 'Ver 8\.'
port=$(python3 - <<'PY'
import socket
with socket.socket() as s:
    s.bind(('127.0.0.1', 0))
    print(s.getsockname()[1])
PY
)
echo "Instance: $dir (127.0.0.1:$port)"
opts=(--no-defaults --basedir="$base" --datadir="$dir/data" --tmpdir="$dir"
      --socket="$dir/mysql.sock" --pid-file="$dir/mysql.pid" --log-error="$dir/mysql.log"
      --secure-file-priv=NULL --skip-log-bin --mysqlx=OFF --skip-name-resolve
      --bind-address=127.0.0.1 --port="$port")
"$server" "${opts[@]}" --initialize-insecure

# Apply the random root password during startup, before accepting TCP connections.
root_pass=$(openssl rand -hex 32)
trap 'rm -f "$dir/init.sql"' EXIT
echo "ALTER USER 'root'@'localhost' IDENTIFIED BY '$root_pass';" > init.sql
cat > root.cnf <<EOF
[client]
user=root
password=$root_pass
protocol=socket
socket=$dir/mysql.sock
EOF
cat > client.sh <<EOF
#!/usr/bin/env bash
export HOME='$dir' MYSQL_TEST_LOGIN_FILE='$dir/no-login' MYSQL_HISTFILE=/dev/null
export LD_LIBRARY_PATH='$LD_LIBRARY_PATH'
unset MYSQL_PWD MYSQL_HOST MYSQL_TCP_PORT MYSQL_UNIX_PORT
exec '$client' --defaults-file='$dir/root.cnf' "\$@"
EOF
chmod 700 client.sh
"$server" "${opts[@]}" --init-file="$dir/init.sql" --daemonize
trap 'rm -f "$dir/init.sql"; ./client.sh -e SHUTDOWN' EXIT
for app in auth calorie expense; do
    pass=$(openssl rand -hex 32)
    ./client.sh <<SQL
CREATE DATABASE ${app}_test CHARACTER SET utf8mb4 COLLATE utf8mb4_general_ci;
CREATE USER '$app'@'127.0.0.1' IDENTIFIED BY '$pass';
GRANT ALL ON \`${app}\_test\`.* TO '$app'@'127.0.0.1';
SQL
    echo "export ${app^^}_TEST_DSN='mysql://$app:$pass@127.0.0.1:$port/${app}_test'" >> dsns.sh
done
rm -f init.sql
trap - EXIT
echo "DSNs: source $dir/dsns.sh"
echo "Stop: $dir/client.sh -e SHUTDOWN"

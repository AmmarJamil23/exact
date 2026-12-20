#include <libproc.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
  if (argc != 2) return 2;
  char *end;
  long pid = strtol(argv[1], &end, 10);
  if (*end || pid < 2 || pid > INT_MAX) return 2;
  struct proc_bsdinfo proc;
  char path[PROC_PIDPATHINFO_MAXSIZE];
  if (proc_pidinfo((int)pid, PROC_PIDTBSDINFO, 0, &proc, sizeof(proc)) != sizeof(proc)
      || !proc_pidpath((int)pid, path, sizeof(path))) {
    perror("inspect note process");
    return 1;
  }
  printf("%llu.%06llu\n%s\n", (unsigned long long)proc.pbi_start_tvsec,
         (unsigned long long)proc.pbi_start_tvusec, path);
  return 0;
}

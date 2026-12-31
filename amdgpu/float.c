/*
 * Checks that several threads can do sums with SSE at once, which is what the code of the screens does.
 * This file is compiled with SSE: outside `fpu_kernel_enter` it must not touch any `double`.
 */
#include <sys/param.h>
#include <sys/systm.h>
#include <sys/proc.h>
#include <linux/completion.h>
#include <linux/kthread.h>
#include <linux/fpu.h>
#include "program.h"

struct sums {
	struct completion done;
	int number;
	int wrong;
};

/* It stops half way, so that the others leave theirs in the registers. */
static noinline int
add(int number)
{
	static int asleep;
	double sum = number, step = 0.5 + number;
	int i;

	for (i = 1; i <= 200000; i++) {
		sum += step;
		if (i % 50000 == 0)
			tsleep_nsec(&asleep, PWAIT, "sums", MSEC_TO_NSEC(10));
	}
	return sum == number + 200000 * (0.5 + number);
}

static int
sum_thread(void *argument)
{
	struct sums *sums = argument;

	kernel_fpu_begin();
	kernel_fpu_begin();
	sums->wrong = !add(sums->number);
	kernel_fpu_end();
	sums->wrong |= !add(sums->number + 1);
	kernel_fpu_end();
	complete(&sums->done);
	return 0;
}

int
check_float(void)
{
	static struct sums all[8];
	int i, wrong = 0;

	for (i = 0; i < nitems(all); i++) {
		init_completion(&all[i].done);
		all[i].number = i * 10;
		if (IS_ERR(kthread_run(sum_thread, &all[i], "sums")))
			return 1;
	}
	for (i = 0; i < nitems(all); i++) {
		wait_for_completion(&all[i].done);
		wrong |= all[i].wrong;
	}
	if (wrong)
		printf("driver: the sums of several threads get mixed\n");
	return wrong;
}

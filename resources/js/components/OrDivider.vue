<template>
  <div class="or"><span />or<span /></div>
</template>

<style scoped>
.or {
  display: flex;
  align-items: center;
  gap: 12px;
  margin: 20px 0;
  color: var(--faint);
  font-size: 12px;
}

span {
  flex: 1;
  height: 1px;
  background: var(--line);
}
</style>

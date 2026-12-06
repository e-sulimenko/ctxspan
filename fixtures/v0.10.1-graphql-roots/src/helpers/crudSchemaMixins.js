function queryMixin(options) {
  return {[options.type.name]: options};
}

function mutationsMixin(options) {
  return {[options.type.name]: options};
}

function queryArgumentsMixin() {
  return {args: {}};
}

module.exports = {queryMixin, mutationsMixin, queryArgumentsMixin};
